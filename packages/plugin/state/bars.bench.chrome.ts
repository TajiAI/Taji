// `bars.bench.ts` in headless Chrome (V8, as the window runs it), on a cross-origin-isolated page so `performance.now`
// is not coarsened to 0.1 ms; with the long animation frames seen while the load arrives a frame a task.
//
//   bun run state/bars.bench.chrome.ts [rounds]     prints one JSON line a round
import { chromium } from "playwright-core";

const rounds = Number(process.argv[2] ?? 3);
const built = await Bun.build({ entrypoints: [new URL("./bars.bench.ts", import.meta.url).pathname], target: "browser", format: "esm" });
if (!built.success) throw new AggregateError(built.logs, "bars.bench.ts did not build");
const script = await built.outputs[0]!.text();
const isolated = { "cross-origin-opener-policy": "same-origin", "cross-origin-embedder-policy": "require-corp" };
const server = Bun.serve({
  port: 0,
  fetch: (request) =>
    new URL(request.url).pathname === "/bench.js"
      ? new Response(script, { headers: { ...isolated, "content-type": "text/javascript" } })
      : new Response('<!doctype html><script type="module">import { benchBars } from "/bench.js"; window.benchBars = benchBars;</script>', { headers: { ...isolated, "content-type": "text/html" } }),
});
// The cached Chromium build does not match playwright-core; the installed Chrome is the same engine.
const browser = await chromium.launch({ channel: "chrome", headless: true });
try {
  for (let round = 0; round < rounds; round++) {
    const page = await browser.newPage();
    await page.goto(`http://127.0.0.1:${server.port}/`);
    await page.waitForFunction(() => "benchBars" in window);
    const result = await page.evaluate(async () => {
      type Loaf = PerformanceEntry & { blockingDuration: number; scripts: { invoker: string; duration: number }[] };
      const loaf: { duration: number; blocking: number; scripts: string[] }[] = [];
      const watch = new PerformanceObserver((list) => {
        for (const one of list.getEntries() as Loaf[]) loaf.push({ duration: one.duration, blocking: one.blockingDuration, scripts: one.scripts.map((s) => `${s.invoker} ${s.duration.toFixed(1)}`) });
      });
      const bench = (window as unknown as { benchBars: (phase: (at: string) => void) => Promise<object> }).benchBars;
      const out = await bench((at) => (at === "tasks" ? watch.observe({ type: "long-animation-frame", buffered: false }) : watch.disconnect()));
      return { ...out, isolated: crossOriginIsolated, loaf_observed: PerformanceObserver.supportedEntryTypes.includes("long-animation-frame"), long_animation_frames: loaf };
    });
    console.log(JSON.stringify({ round, chrome: browser.version(), ...result }));
    await page.close();
  }
} finally {
  await browser.close();
  server.stop();
}
