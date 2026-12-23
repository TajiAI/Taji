// `plugin_install_gate.sh`'s sheet check: the consent page (`ui/src/sheet/Install.tsx`) in a headless Chromium. On a page
// nonce the sheet's page reads the offer but its Install is refused `scope`; on a sheet nonce Install stays disabled until
// the skill's box is scrolled to its end, then a click installs.
// Usage: bun run ui/walk/install_page.ts <origin> <page nonce> <sheet nonce> <id>   (exit 0 on a pass; each check one line)
import { chromium, type Page } from "playwright-core";

const [origin, pageNonce, sheetNonce, id] = process.argv.slice(2);
if (!origin || !pageNonce || !sheetNonce || !id) {
  console.error("usage: install_page.ts <origin> <page nonce> <sheet nonce> <id>");
  process.exit(2);
}
let failed = 0;
function is(what: string, want: string, got: string) {
  const ok = want === got;
  console.log(`${ok ? "PASS" : "FAIL"}  ${what}${ok ? "" : `: want ${JSON.stringify(want)}, got ${JSON.stringify(got)}`}`);
  if (!ok) failed++;
}

const WAIT = 60_000;
const pane = "[data-eid='link.sheet'][data-form='install']";
const attr = (page: Page, name: string) => page.locator(pane).getAttribute(name).then((got) => got ?? "");
/** The consent page on `nonce`, its skill's box scrolled to its end. */
async function opened(page: Page, nonce: string) {
  await page.goto(`${origin}/app/sheet/?n=${nonce}&form=install&target=${id}`, { waitUntil: "load" });
  await page.locator(`${pane} [data-eid='plugins.text']`).waitFor({ timeout: WAIT });
}
const scrolled = (page: Page) =>
  page.locator(`${pane} [data-eid='plugins.text']`).evaluate((box) => {
    box.scrollTop = box.scrollHeight;
  });

const browser = await chromium.launch();
try {
  const errors: string[] = [];
  const page = await browser.newPage({ viewport: { width: 420, height: 832 } });
  page.on("pageerror", (err) => errors.push(String(err)));

  await opened(page, pageNonce);
  await scrolled(page);
  await page.waitForFunction((sel) => document.querySelector(sel)?.getAttribute("data-armed") === "true", pane, { timeout: WAIT });
  await page.locator(`${pane} [data-eid='plugins.install']`).click();
  await page.locator(`${pane} [data-eid='plugins.said']`).waitFor({ timeout: WAIT });
  is("on a page nonce, Install is refused", "scope", await page.locator(`${pane} [data-eid='plugins.said']`).getAttribute("data-error").then((got) => got ?? ""));

  await opened(page, sheetNonce);
  is("Install is disabled while the skill is unread", "false", await attr(page, "data-armed"));
  is("the button says so", "true", String(await page.locator(`${pane} [data-eid='plugins.install']`).isDisabled()));
  await scrolled(page);
  await page.waitForFunction((sel) => document.querySelector(sel)?.getAttribute("data-armed") === "true", pane, { timeout: WAIT });
  is("scrolled to its end, Install is armed", "true", await attr(page, "data-armed"));
  await page.locator(`${pane} [data-eid='plugins.install']`).click();
  await page.waitForFunction((sel) => document.querySelector(sel)?.getAttribute("data-state") !== "posting" && document.querySelector(sel)?.getAttribute("data-state") !== "idle", pane, { timeout: WAIT });
  const said = await page.locator(`${pane} [data-eid='plugins.said']`).textContent().catch(() => null);
  is(`a click installs${said ? ` (said: ${said})` : ""}`, "done", await attr(page, "data-state"));
  is("no page error", "", errors.join("; "));
} catch (err) {
  console.log(`FAIL  the consent page: ${String(err).split("\n")[0]}`);
  failed++;
} finally {
  await browser.close();
}
process.exit(failed === 0 ? 0 : 1);
