// `plugin_gate.sh`'s page check: the `hello` example's page (`?view=hello`)
// renders in a headless Chromium, reads the plugin's node and posts its verb.
// Usage: bun run ui/walk/plugin_page.ts <ui/open url>   (exit 0 on a pass; each check one line)
import { chromium } from "playwright-core";

const url = process.argv[2];
if (!url) {
  console.error("usage: plugin_page.ts <url>");
  process.exit(2);
}
let failed = 0;
function is(what: string, want: string, got: string) {
  const ok = want === got;
  console.log(`${ok ? "PASS" : "FAIL"}  ${what}${ok ? "" : `: want ${JSON.stringify(want)}, got ${JSON.stringify(got)}`}`);
  if (!ok) failed++;
}

const browser = await chromium.launch();
try {
  const page = await browser.newPage({ viewport: { width: 1280, height: 832 } });
  const errors: string[] = [];
  const console_: string[] = [];
  page.on("pageerror", (err) => errors.push(String(err)));
  page.on("console", (msg) => {
    if (msg.type() === "error" || msg.type() === "warning") console_.push(`${msg.type()}: ${msg.text()}`);
  });
  await page.goto(`${url}&view=hello`, { waitUntil: "load" });
  const waves = page.locator("[data-eid=hello\\.waves]");
  try {
    await waves.waitFor({ timeout: 20_000 });
  } catch (err) {
    const eids = await page.evaluate(() => Array.from(document.querySelectorAll("[data-eid]")).slice(0, 12).map((e) => e.getAttribute("data-eid")));
    console.log(`     the page never showed hello.waves; eids on screen: ${JSON.stringify(eids)}; console: ${console_.slice(0, 5).join(" | ")}; errors: ${errors.slice(0, 3).join(" | ")}`);
    throw err;
  }
  const shown = (await waves.textContent()) ?? "";
  const before = Number(/^(\d+) waves$/.exec(shown)?.[1] ?? Number.NaN);
  is("the hello page renders off its node", "<n> waves", Number.isNaN(before) ? shown : "<n> waves");
  await page.locator("[data-eid=hello\\.wave]").click();
  const want = `${before + 1} waves`;
  await page.waitForFunction((want) => document.querySelector("[data-eid='hello.waves']")?.textContent === want, want, { timeout: 10_000 });
  is("a click on Wave posts the verb and the page rereads", want, (await waves.textContent()) ?? "");
  is("no page error", "", errors.join("; "));
} catch (err) {
  console.log(`FAIL  the page: ${String(err).split("\n")[0]}`);
  failed++;
} finally {
  await browser.close();
}
process.exit(failed === 0 ? 0 : 1);
