// One still per scene, loaded as `reach.ts` loads it (`play.ts` `openScene`): settled, or `@<ms>` of the page's time (`play.ts`
// `step`, a frame of real time to each of the page's) after `play` returns with motion on, so an animation is caught mid-flight. Each scene's page error or `console.error` prints; any makes the exit non-zero.
//
//   bun run mock/app/still.ts <out dir> <scene>[@<ms>] … [--bare] [--eid <eid>] [--scale 1|2] [--size 1440x900]
//
//   --bare   the film layer (`.film-layer`) hidden
//   --eid    only the first `[data-eid="<eid>"]`, not the viewport
import { mkdirSync } from "node:fs";
import { chromium } from "playwright-core";
import { openScene, step, why } from "./play";
import { PACKED } from "./packed";
import { serveProd } from "./prod";
import { SCENES } from "./scenes";

const args = process.argv.slice(2);
const flag = (name: string) => (args.includes(name) ? args[args.indexOf(name) + 1] : undefined);
const valued = new Set(["--eid", "--scale", "--size"].map((name) => args.indexOf(name) + 1).filter((at) => at > 0));
const [out, ...asked] = args.filter((one, at) => !one.startsWith("--") && !valued.has(at));
const bare = args.includes("--bare");
const eid = flag("--eid");
const scale = Number(flag("--scale") ?? 2);
const [width, height] = (flag("--size") ?? "1440x900").split("x").map(Number);
if (!out || !asked.length) throw new Error("usage: still.ts <out dir> <scene>[@<ms>] … [--bare] [--eid <eid>] [--scale 1|2] [--size 1440x900]");

const shots = asked.map((name) => {
  const [id, ms] = name.split("@");
  const scene = SCENES.find((one) => one.id === id);
  if (!scene) throw new Error(`no scene "${id}"`);
  return { name, scene: { ...scene, width, height }, ms: ms === undefined ? null : Number(ms) };
});

mkdirSync(out, { recursive: true });
const { base, close } = await serveProd(undefined, [], { plugins: PACKED });
const browser = await chromium.launch({ channel: "chrome", headless: true });
let failed = false;
try {
  for (const { name, scene, ms } of shots) {
    const path = `${out}/${name}.png`;
    try {
      const { page, errors } = await openScene(browser, base, scene, { scale, settle: ms === null, ...(ms !== null && { media: async () => {} }) });
      if (ms) await step(page, ms);
      if (bare) await page.addStyleTag({ content: ".film-layer { display: none !important; }" });
      await (eid ? page.locator(`[data-eid="${eid}"]`).first().screenshot({ path }) : page.screenshot({ path }));
      await page.close();
      for (const one of new Set(errors)) console.log(`${name}: ${one}`);
      failed ||= errors.length > 0;
      console.log(path);
    } catch (e) {
      console.log(`${name}: ${why(e)}`);
      failed = true;
    }
  }
} finally {
  await browser.close();
  await close();
}
process.exit(failed ? 1 : 0);
