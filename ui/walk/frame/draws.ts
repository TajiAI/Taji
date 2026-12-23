// `frame_gate.sh`'s `draws` and `tokens` rows, in Taji's own window (`window/`, attached to the gate's kernel as
// `ui/walk/window.ts` launches it) on a desk the gate gave an `outsider.levels` pane: the pane draws its frame, the frame
// draws its own product's history rows and then a live one, and a `data-tip` in it shows the kit's tip (`tips`); every `--*` the theme's sheets (`/app/frame/kit.css`, the
// page's `main.tsx` four) set on `:root` computes alike in the frame and the page. The page's component sheets' `:root`
// defaults (liquikit's, the Agent's Tailwind) are its own: a frame using those components bundles their sheets. Closing the window quits Taji. Each check one `PASS|FAIL  <words>` line.
//
//   bun walk/frame/draws.ts <base url>   (env TAJI_WIRE, TAJI_STATE_DIR, TAJI_BIN)
import { createRequire } from "node:module";
import { join } from "node:path";
import { _electron, type Frame, type Page } from "playwright-core";
import { within } from "../within";

const [base] = process.argv.slice(2) as [string];
const ROOT = join(import.meta.dir, "../../..");
const WAIT = 60_000;
const PANE = '.pane[data-kind="outsider.levels"]';

let failed = 0;
const line = (ok: boolean, words: string) => {
  if (!ok) failed++;
  console.log(`${ok ? "PASS" : "FAIL"}  ${words}`);
};
const count = (at: Frame, prefix: string) => at.locator(`[data-eid^="${prefix}"]`).count();

/** Every `--*` on `:root`, by name, `name:value`. */
const tokens = (at: Page | Frame) =>
  at.evaluate(() => {
    const computed = getComputedStyle(document.documentElement);
    const names = Array.from({ length: computed.length }, (_, i) => computed[i]!).filter((name) => name.startsWith("--"));
    return names.sort().map((name) => `${name}:${computed.getPropertyValue(name)}`);
  });

const electron = createRequire(join(ROOT, "window/package.json"))("electron") as string;
const app = await within(_electron.launch({ executablePath: electron, args: [join(ROOT, "window")], chromiumSandbox: true, env: { ...process.env } as Record<string, string> }), 60_000, "Electron's launch");
try {
  const page = await within(app.firstWindow(), 60_000, "the first window");
  await page.waitForURL((u) => u.toString().startsWith(`${base}/app/`), { timeout: 60_000 });
  const drawn = await page.waitForSelector(`${PANE} iframe.framed`, { timeout: WAIT }).then(
    () => null,
    async () => (await page.locator(PANE).innerText().catch(() => "")) || "no outsider.levels pane",
  );
  line(drawn === null, `the window's outsider.levels pane holds its frame${drawn ? `: ${drawn}` : ""}`);
  // The iframe's frame, attached before its document navigates (`page.frames()` by URL races that).
  const frame = await page.locator(`${PANE} iframe.framed`).elementHandle().then((one) => one?.contentFrame());
  if (!frame) throw new Error("no frame in the outsider.levels pane");
  const history = await frame.waitForSelector('[data-eid^="outsider.levels.history."]', { timeout: WAIT }).then(
    () => count(frame, "outsider.levels.history."),
    () => 0,
  );
  const live = await frame.waitForSelector('[data-eid^="outsider.levels.live."]', { timeout: WAIT }).then(
    () => true,
    () => false,
  );
  line(history > 0 && live, `draws: the frame shows ${history} history rows of outsider.levels, then ${live ? "a live row" : "no live row"}`);
  const [mine, theirs] = [await tokens(page), await tokens(frame)];
  const name = (one: string) => one.slice(0, one.indexOf(":"));
  const differ = theirs.filter((one) => !mine.includes(one)).map((one) => `frame ${one}, page ${mine.find((that) => name(that) === name(one)) ?? "unset"}`);
  line(theirs.length > 0 && differ.length === 0, `tokens: ${theirs.length} --* on the frame's :root, ${differ.length} differing on the page${differ.length ? `: ${differ.slice(0, 6).join("; ")}` : ""}`);
  // The frame mounts the kit's Tip: a `data-tip` under #root, hovered, shows a `.tip` in the frame painted in `:root`'s --tooltip.
  await frame.evaluate(() => document.querySelector("#root > *")?.setAttribute("data-tip", "gate tip"));
  await frame.locator("#root > *").first().hover({ timeout: WAIT });
  const tip = frame.locator(".tip");
  const shown = await tip.first().waitFor({ state: "visible", timeout: WAIT }).then(
    () => true,
    () => false,
  );
  const [said, paint, want] = shown
    ? await frame.evaluate(() => {
        const rgb = (css: string) => {
          const probe = document.createElement("i");
          probe.style.backgroundColor = css;
          document.body.append(probe);
          const out = getComputedStyle(probe).backgroundColor;
          probe.remove();
          return out;
        };
        const one = document.querySelector(".tip")!;
        return [one.textContent ?? "", getComputedStyle(one).backgroundColor, rgb("var(--tooltip)")];
      })
    : ["", "none", "none"];
  line(shown && said === "gate tip" && paint === want, `tips: a data-tip in the frame shows ${shown ? `a .tip reading "${said}"` : "no .tip"}, background ${paint}, :root's --tooltip ${want}`);
} catch (e) {
  line(false, `the draws row threw: ${String(e)}`);
} finally {
  await within(app.close(), 60_000, "Electron's close").catch(() => app.process().kill("SIGKILL"));
}
process.exit(failed);
