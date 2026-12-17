// The link sheet's seal at the first Link, the welcome's unlock by the backup password and its wipe, and Connections'
// forget, each played through the sheet's frame (`kernel.ts` `sheetFrame`, the window's view in the mock) on a production build: what each opened or
// voided reaches the fake kernel, and the page never draws a password field or the password the seal made.
//
//   bun run mock/app/welcome.ts        (exit code = FAIL count)
import { chromium, type Page } from "playwright-core";
import { HANG_MS, loaded, quiet } from "./play";
import { serveProd } from "./prod";
import { NOW } from "./scenes";

const PASSWORD = "SYNTH-ETICS-ONLY2-TEST3";
const app = await serveProd();
const browser = await chromium.launch({ channel: "chrome", headless: true });
let fails = 0;

const vaultOf = (page: Page) => page.evaluate(() => (window as unknown as { __tree: { link: { vault: { state: string } } } }).__tree.link.vault.state);
/** The page's own document, the frame's excluded: no password field, no password text. */
const pageHolds = (page: Page, text: string | null) =>
  page.evaluate((text) => document.querySelectorAll('input[type="password"]').length > 0 || (text !== null && document.body.innerText.includes(text)), text);

async function check(name: string, scene: string, run: (page: Page) => Promise<string | null>) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 832 }, reducedMotion: "reduce" });
  await page.clock.setFixedTime(new Date(NOW * 1000));
  page.setDefaultTimeout(HANG_MS);
  try {
    await page.goto(`${app.base}?scene=${scene}`, { waitUntil: "load" });
    await loaded(page);
    const said = await run(page);
    console.log(`${said === null ? "PASS" : "FAIL"} ${name}${said === null ? "" : `: ${said}`}`);
    if (said !== null) fails++;
  } catch (e) {
    console.log(`FAIL ${name}: ${String(e).split("\n")[0]}`);
    fails++;
  }
  await page.close();
}

await check("the seal goes through the link sheet's view at the first Link", "link-unsealed", async (page) => {
  const view = page.frameLocator("iframe.mock-sheet");
  await view.getByRole("button", { name: "Continue" }).click();
  await view.getByRole("button", { name: "Seal your vault with Touch ID" }).click();
  const shown = await view.locator('[data-eid="link.sheet.saved.password"]').innerText();
  if (await pageHolds(page, shown)) return "the page holds the password or a password field";
  if ((await vaultOf(page)) !== "unsealed") return "the vault sealed before I saved it";
  await view.getByRole("button", { name: "I saved it" }).click();
  await view.locator('[data-eid="link.sheet.key"]').waitFor();
  return (await vaultOf(page)) === "unlocked" ? null : "the vault did not open";
});

await check("Forget takes no click the moment the view moves, and takes one once it has stood", "connections-vault", async (page) => {
  await page.locator('[data-eid="vault.page.forget"]').click();
  const forget = page.frameLocator("iframe.mock-sheet").locator('[data-eid="link.sheet.forget"]');
  await forget.waitFor();
  await loaded(page);
  await quiet(page);
  // The page moves the view under the pointer, then the click lands at once.
  const moved = await page.evaluate(async () => {
    const frame = document.querySelector<HTMLIFrameElement>("iframe.mock-sheet")!;
    const box = frame.getBoundingClientRect();
    const sheet = (window as unknown as { taji: { sheet: { place(r: object): Promise<void> } } }).taji.sheet;
    await sheet.place({ x: box.x - 1, y: box.y, width: box.width, height: box.height });
    frame.contentDocument!.querySelector<HTMLButtonElement>('[data-eid="link.sheet.forget"]')!.click();
    return true;
  });
  await loaded(page);
  await quiet(page);
  if (!moved || (await vaultOf(page)) === "unsealed") return "a click the moment the view moved forgot the vault";
  await quiet(page);
  await forget.click();
  await page.locator("iframe.mock-sheet").waitFor({ state: "detached" });
  return (await vaultOf(page)) === "unsealed" ? null : "a click after the view stood did not forget the vault";
});

await check("the unlock by the backup password goes through the view", "vault-locked", async (page) => {
  const view = page.frameLocator("iframe.mock-sheet");
  await view.getByRole("button", { name: "Use backup password" }).click();
  await view.locator('[data-eid="first.password"]').fill(PASSWORD);
  if (await pageHolds(page, PASSWORD)) return "the page holds the password or a password field";
  await view.getByRole("button", { name: "Unlock" }).click();
  await page.locator('[data-eid="first"][data-stage="board"]').waitFor();
  return (await vaultOf(page)) === "unlocked" ? null : "the vault did not open";
});

await check("the welcome's wipe goes through the view, then the page's hero stands", "vault-locked", async (page) => {
  const view = page.frameLocator("iframe.mock-sheet");
  await view.getByRole("button", { name: "Forgot the password? Forget everything" }).click();
  await view.locator('[data-eid="first.wipe.confirm"]').click();
  await page.locator("iframe.mock-sheet").waitFor({ state: "detached" });
  await page.locator('[data-eid="first.enter"]').waitFor();
  if (await pageHolds(page, null)) return "the page holds a password field";
  return (await vaultOf(page)) === "unsealed" ? null : "the vault was not forgotten";
});

await check("Connections' forget goes through the view", "connections-vault", async (page) => {
  await page.locator('[data-eid="vault.page.forget"]').click();
  await page.frameLocator("iframe.mock-sheet").locator('[data-eid="link.sheet.forget"]').click();
  await page.locator("iframe.mock-sheet").waitFor({ state: "detached" });
  return (await vaultOf(page)) === "unsealed" ? null : "the vault was not forgotten";
});

await browser.close();
await app.close();
process.exit(fails);
