// The author's walk: from the home page of the site `make docs-dev` serves (this starts it and stops it), each plugin kind of
// `PLUGIN_KINDS` reaches its page and a captured output of its example in at most three clicks on visible links. The kinds,
// pages and examples are `engine/crates/taji-docs/tests/docs.rs`'s `PLUGIN_KINDS` and `COVERS`; a kind whose `UNCOVERED`
// row excuses its example must still reach its page. The site's search box is no route here: Pagefind indexes a
// build, and the dev server has none (`src/theme/SearchBar.tsx`).
//
//   node docs-site/walk.ts     needs `pnpm --dir docs-site install` and headless Chromium; exit code = FAIL count
//
// One line per kind: PASS with the clicks it took, SKIP with the reason its example cannot be captured once its page is
// reached, or FAIL with what it lacks and how far it got.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import path from 'node:path';
import { chromium, type Page } from 'playwright-core';
import { REPO, pages, route } from './lib/pages.ts';

const CLICKS = 3;
const BOOT_MS = 180_000;
const SHOWN_MS = 30_000;

const rust = fs.readFileSync(path.join(REPO, 'engine/crates/taji-docs/tests/docs.rs'), 'utf8');
const table = /const PLUGIN_KINDS[^=]*=\s*&\[(.*?)\n\];/s.exec(rust)?.[1] ?? '';
const kinds = [...table.matchAll(/\(\s*"([^"]+)",\s*&\[/g)].map((m) => m[1]);
if (kinds.length === 0) throw new Error('docs.rs: no PLUGIN_KINDS');
const covers = new Map(
  [...rust.matchAll(/\(\s*"kind",\s*"([^"]+)",\s*"([^"]*)",\s*"([^"]*)",\s*"[^"]*",?\s*\)/g)].map((m) => [
    m[1],
    { page: m[2].split('#')[0], example: m[3] },
  ]),
);

// The reasons `UNCOVERED` gives for a kind whose row excuses its example; one stands only once `COVERS` names its page.
const excused = new Map(
  [
    ...(/const UNCOVERED[^=]*=\s*&\[(.*?)\n\];/s.exec(rust)?.[1] ?? '').matchAll(
      /\(\s*"kind",\s*"([^"]+)",\s*&\[([^\]]*)\],\s*"((?:[^"\\]|\\.)*)",?\s*\)/g,
    ),
  ]
    .filter((m) => m[2].includes('"example"'))
    .map((m) => [m[1], m[3]]),
);

type Shown = { fences: string[]; images: string[] };
const bare = (s: string) => s.replace(/\s/g, '');

// The pages that show a captured output of `example` (a file directly in it; its sources sit a directory down), by route.
function showing(example: string): Map<string, Shown> {
  const out = new Map<string, Shown>();
  for (const page of pages()) {
    const text = fs.readFileSync(path.join(REPO, page), 'utf8');
    const own = (ref: string) => path.posix.dirname(path.posix.join(path.posix.dirname(page), ref)) === example;
    const fences = [...text.matchAll(/^```[^\n]*\bfile="([^"]+)"[^\n]*\n(.*?)^```$/gms)].filter((m) => own(m[1])).map((m) => bare(m[2]));
    const images = [...text.matchAll(/!\[[^\]]*\]\(([^)\s]+\.png)\)/g)].filter((m) => own(m[1])).map((m) => path.posix.basename(m[1], '.png'));
    if (fences.length + images.length > 0) out.set(route(page) as string, { fences, images });
  }
  return out;
}

const freePort = () =>
  new Promise<number>((done) => {
    const s = net.createServer().listen(0, '127.0.0.1', () => {
      const { port } = s.address() as net.AddressInfo;
      s.close(() => done(port));
    });
  });

const port = await freePort();
const base = `http://127.0.0.1:${port}`;
const site = path.join(REPO, 'docs-site');
// pnpm's shim, which `make docs-dev` runs too, sets the `NODE_PATH` the plugins resolve from, then `exec`s node: one PID.
const server = spawn(path.join(site, 'node_modules/.bin/docusaurus'), ['start', '--no-open', '--host', '127.0.0.1', '--port', String(port)], {
  cwd: site,
  env: { ...process.env, DOCS_URL: 'https://docs.taji.is', DOCS_BASE_URL: '/' },
  stdio: ['ignore', 'ignore', 'pipe'],
});
process.on('exit', () => server.kill());
let errors = '';
server.stderr.on('data', (d) => (errors = `${errors}${d}`.slice(-4000)));

async function ready(): Promise<void> {
  for (const end = Date.now() + BOOT_MS; Date.now() < end; await new Promise((r) => setTimeout(r, 500))) {
    if (server.exitCode !== null) throw new Error(`docs server exited ${server.exitCode}: ${errors}`);
    if (await fetch(base).then((r) => r.ok, () => false)) return;
  }
  throw new Error(`docs server: no answer in ${BOOT_MS / 1000}s`);
}

// Docusaurus moves the URL before it renders the page there, so the old heading is not enough; the canonical link is the new
// page's own, but on a first load it lands before the body.
async function settled(page: Page, at: string): Promise<void> {
  await page.waitForFunction((p) => document.querySelector<HTMLLinkElement>('link[rel=canonical]')?.href.endsWith(p), `docs.taji.is${at}`);
  await page.locator('main h1').first().waitFor();
}

/** The routes a reader can click to from the page as it stands, each with the `href` clicked. */
async function links(page: Page): Promise<Map<string, string>> {
  const found = await page.locator('a[href]').evaluateAll((as) =>
    as
      .filter((a) => a.checkVisibility({ visibilityProperty: true }))
      .map((a) => [(a as HTMLAnchorElement).href, a.getAttribute('href') as string]),
  );
  const out = new Map<string, string>();
  for (const [url, href] of found) {
    const u = new URL(url);
    if (u.origin === base && !out.has(u.pathname)) out.set(u.pathname, href);
  }
  return out;
}

type Step = { to: string; href: string };

await ready();
const browser = await chromium.launch({ headless: true });
const page = await browser.newPage({ viewport: { width: 1440, height: 1000 } });

const paths = new Map<string, Step[]>([['/', []]]);
const seen = new Map<string, Map<string, string>>();
async function linksOf(at: string): Promise<Map<string, string>> {
  let out = seen.get(at);
  if (!out) {
    await page.goto(base + at);
    await settled(page, at);
    out = await links(page);
    seen.set(at, out);
  }
  return out;
}

/** The shortest clicks from home to `target`, breadth first, at most `CLICKS`. */
async function reach(target: string): Promise<Step[] | null> {
  for (let depth = 0; depth < CLICKS && !paths.has(target); depth++) {
    for (const [at, to] of [...paths].filter(([, p]) => p.length === depth)) {
      for (const [next, href] of await linksOf(at)) {
        if (!paths.has(next)) paths.set(next, [...to, { to: next, href }]);
      }
      if (paths.has(target)) break;
    }
  }
  return paths.get(target) ?? null;
}

async function click(steps: Step[]): Promise<void> {
  await page.goto(`${base}/`);
  await settled(page, '/');
  for (const { to, href } of steps) {
    await page.locator(`a[href="${href}"]`).filter({ visible: true }).first().click();
    await page.waitForURL((u) => u.pathname === to);
    await settled(page, to);
  }
}

// A first load renders the page's code blocks after its heading, so the example is waited for, not read once.
async function shows({ fences, images }: Shown): Promise<boolean> {
  return page
    .waitForFunction(
      ([fences, images]) => {
        const code = [...document.querySelectorAll('main pre')].map((p) => (p.textContent ?? '').replace(/\s/g, ''));
        if (fences.some((f) => code.some((c) => c.includes(f)))) return true;
        return images.some((name) => [...document.querySelectorAll<HTMLImageElement>(`main img[src*="${name}"]`)].some((img) => img.checkVisibility()));
      },
      [fences, images] as const,
      { timeout: SHOWN_MS },
    )
    .then(
      () => true,
      () => false,
    );
}

const trail = (steps: Step[]) => ['/', ...steps.map((s) => s.to)].join(' → ');

type Verdict = 'PASS' | 'SKIP' | 'FAIL';

async function walk(kind: string): Promise<[Verdict, string]> {
  const row = covers.get(kind);
  if (!row) return ['FAIL', 'no page: docs.rs has no COVERS row for this kind'];
  const target = route(row.page) as string;
  const toPage = await reach(target);
  if (!toPage) return ['FAIL', `${target} is over ${CLICKS} clicks from /`];
  await click(toPage);
  if (!row.example) {
    const why = excused.get(kind);
    return why ? ['SKIP', `${why} (${trail(toPage)})`] : ['FAIL', `no captured example (${trail(toPage)})`];
  }
  const examples = showing(row.example);
  let steps = toPage;
  if (!examples.has(target)) {
    // The example sits on another page: one more click from the kind's page.
    const onward = [...(await linksOf(target))].find(([to]) => examples.has(to));
    if (!onward || toPage.length === CLICKS) return ['FAIL', `${row.example} is not within ${CLICKS} clicks (${trail(toPage)})`];
    steps = [...toPage, { to: onward[0], href: onward[1] }];
    await click(steps);
  }
  const end = steps.at(-1)?.to ?? '/';
  if (!(await shows(examples.get(end) as Shown))) return ['FAIL', `${end} does not render ${row.example} (${trail(steps)})`];
  return ['PASS', `${steps.length} clicks, ${trail(steps)}`];
}

let failed = 0;
for (const kind of kinds) {
  const [verdict, how] = await walk(kind).catch((e: Error): [Verdict, string] => ['FAIL', e.message.split('\n')[0]]);
  if (verdict === 'FAIL') failed++;
  console.log(`${verdict} ${kind}: ${how}`);
}
await browser.close();
server.kill();
process.exitCode = failed;
