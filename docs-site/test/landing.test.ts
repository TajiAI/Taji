// Drives the built landing in Chromium, served by `serve.ts`; needs `pnpm build` first.
import assert from 'node:assert/strict';
import http from 'node:http';
import type { AddressInfo } from 'node:net';
import path from 'node:path';
import { after, before, test } from 'node:test';
import { chromium, type Browser } from 'playwright-core';
import { REPO } from '../lib/pages.ts';
import { handler } from '../serve.ts';

const server = http.createServer(handler(path.join(REPO, 'docs-site', 'build')));
let browser: Browser;
let base: string;

before(async () => {
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done));
  base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  browser = await chromium.launch({ headless: true });
});
after(async () => {
  server.close();
  await browser?.close();
});

test('each Try it recipe takes the pointer on its own panel', async () => {
  const page = await browser.newPage({ viewport: { width: 1440, height: 1000 } });
  await page.goto(`${base}/`);
  const slugs = await page.locator('[role="tabpanel"]').evaluateAll((ps) => ps.map((p) => (p as HTMLElement).dataset.slug as string));
  for (const slug of slugs) {
    await page.locator(`#try-${slug}`).click();
    const panel = page.locator(`[role="tabpanel"][data-slug="${slug}"]`);
    for (const target of [panel.locator('a').last(), panel.locator('pre').first()]) {
      await target.scrollIntoViewIfNeeded();
      const hit = await target.evaluate((el) => {
        const b = el.getBoundingClientRect();
        const at = document.elementFromPoint(b.x + 8, b.y + 8);
        return (at?.closest('[role="tabpanel"]') as HTMLElement | null)?.dataset.slug ?? null;
      });
      assert.equal(hit, slug, `a point on ${slug}'s ${await target.evaluate((el) => el.tagName)} lands on ${hit}`);
    }
  }
  await page.close();
});

test('a list keeps the spacing its own class gives it', async () => {
  const page = await browser.newPage({ viewport: { width: 1440, height: 1000 } });
  await page.goto(`${base}/`);
  const gap = await page.evaluate(() => {
    const pillars = document.querySelector('[class*="pillars"]')!.getBoundingClientRect();
    const theme = document.querySelector('[class*="themes"] li')!.getBoundingClientRect();
    return theme.top - pillars.bottom;
  });
  assert.ok(gap >= 32, `the five themes sit ${gap}px under the pillar cards`);
  const counts = await page.locator('[class*="counts"]').evaluate((el) => parseFloat(getComputedStyle(el).marginBlockStart));
  assert.ok(counts > 0, `the counts row has ${counts}px above it`);
  await page.close();
});
