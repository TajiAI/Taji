import { expect, test } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { PACKED } from "../packed";
import { serveProd } from "../prod";
import { SCENES } from "../scenes";
import { after, at, landing, load, page, shoot, spawn, takeawayOf, wait } from "./kit";

// ch6's reel awaited its hand while the hand waited on film time: neither counted as waiting, so film time never stepped.
test("an actor that awaits another actor still waiting on film time does not stall the film", async () => {
  const out = mkdtempSync(join(tmpdir(), "taji-kit-"));
  const { base, close } = await serveProd(undefined, [], { plugins: PACKED });
  try {
    await shoot(join(out, "joined"), base, async () => {
      await load("agent-tool");
      const hand = spawn(() => wait(200));
      await wait(50);
      await after(hand);
      await wait(50);
    });
    expect(Bun.file(join(out, "joined.mp4")).size).toBeGreaterThan(0);
  } finally {
    await close();
    rmSync(out, { recursive: true, force: true });
  }
}, 60_000);

// A take whose browser closed mid-reel hung, its stepping loop's failure never reaching the parked reel.
test("a page that closes mid-reel fails the take instead of hanging it", async () => {
  const out = mkdtempSync(join(tmpdir(), "taji-kit-"));
  const { base, close } = await serveProd(undefined, [], { plugins: PACKED });
  try {
    const take = shoot(join(out, "closed"), base, async () => {
      await load("agent-tool");
      void page.close();
      await wait(500);
    });
    const hung = Bun.sleep(20_000).then(() => "hung");
    expect(await Promise.race([take.then(() => "done", () => "failed"), hung])).toBe("failed");
  } finally {
    await close();
    rmSync(out, { recursive: true, force: true });
  }
}, 60_000);

// ch5's explanation never showed its ask: the mock stamps every takeaway `NOW`, so its card kept the first card's reveal step.
test("a second takeaway posted in a take reveals its own asks", async () => {
  const out = mkdtempSync(join(tmpdir(), "taji-kit-"));
  const { base, close } = await serveProd(undefined, [], { plugins: PACKED });
  const [split, explained] = ["site-edge-split", "site-edge-explain"].map((id) => takeawayOf(SCENES.find((one) => one.id === id)!));
  let asks: string[] = [];
  try {
    await shoot(join(out, "second"), base, async () => {
      await load("site-edge-split");
      const first = landing(0, split!);
      for (const [s, step] of first.steps) await at(s, step);
      await at(first.held, () => {});
      const second = landing(first.held, explained!);
      for (const [s, step] of second.steps) await at(s, step);
      await at(second.held, async () => {
        asks = await page.locator('[data-eid="agent.takeaway.ask"]').allTextContents();
      });
    });
    expect(asks).toEqual(explained!.asks);
  } finally {
    await close();
    rmSync(out, { recursive: true, force: true });
  }
}, 120_000);

// A driver called `__film` before the film layer's chunk had loaded, as the page's load comes before the mock's own mounts.
test("boot waits for the film layer before load returns", async () => {
  const out = mkdtempSync(join(tmpdir(), "taji-kit-"));
  const { base, close } = await serveProd(undefined, [], { plugins: PACKED });
  let kind = "";
  try {
    await shoot(join(out, "boot"), base, async () => {
      await load("agent-tool");
      await page.context().route("**/*.js", async (route) => {
        const response = await route.fetch();
        if ((await response.text()).includes("__film")) await Bun.sleep(8000);
        await route.fulfill({ response });
      });
      await load("site-desk-built");
      kind = await page.evaluate(() => typeof (window as unknown as { __film: unknown }).__film);
    });
    expect(kind).toBe("function");
  } finally {
    await close();
    rmSync(out, { recursive: true, force: true });
  }
}, 120_000);
