import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { llmsTxt, twin } from '../lib/ai-files.ts';
import { GITHUB, REPO, nav, pages, route } from '../lib/pages.ts';

const BUILD = path.join(REPO, 'docs-site', 'build');
const SITE =
  (process.env.DOCS_URL ?? 'https://docs.taji.is').replace(/\/$/, '') +
  (process.env.DOCS_BASE_URL ?? '/').replace(/\/$/, '');
const read = (file: string) => fs.readFileSync(path.join(BUILD, file), 'utf8');
const links = () => [...read('llms.txt').matchAll(/^- \[[^\]]*\]\(([^)]+)\)/gm)].map((m) => m[1]);
const routed = () => pages().flatMap((p) => route(p) ?? []);

test('every page has its Markdown twin', () => {
  const built = fs
    .globSync('**/*.md', { cwd: BUILD })
    .map((f) => `/${f.split(path.sep).join('/')}`)
    .sort();
  assert.deepEqual(built, routed().map((r) => `${r.slice(0, -1)}.md`).sort());
  for (const f of built) assert.match(read(f), /^> Every Taji docs page as Markdown: /);
});

test('llms.txt lists every page once', () => {
  const urls = links();
  assert.equal(new Set(urls).size, urls.length);
  for (const r of routed()) assert.ok(urls.includes(`${SITE}${r.slice(0, -1)}.md`), r);
  const items = nav().flatMap((t) => t.groups.flatMap((g) => g.items));
  const count = (list: typeof items): number => list.reduce((n, i) => n + 1 + count(i.children ?? []), 0);
  assert.equal(urls.length, count(items));
});

test('every URL in llms.txt is the site or GitHub', () => {
  for (const url of links()) assert.ok(url.startsWith(`${SITE}/`) || url.startsWith(GITHUB), url);
});

test('no private path reaches the build', () => {
  const private_ = /docs\/internal|docs\/specs|\.claude\/|(?<![\w@-])site\//;
  const text = /\.(html|md|txt|js|json|xml|css)$/;
  for (const f of fs.globSync('**/*', { cwd: BUILD }).filter((f) => text.test(f))) {
    assert.doesNotMatch(read(f), private_, f);
    assert.ok(!read(f).includes(os.homedir()) && !read(f).includes(REPO), `${f} names a path on the builder's machine`);
  }
});

test('the root llms.txt is the generated one', () => {
  assert.equal(fs.readFileSync(path.join(REPO, 'llms.txt'), 'utf8'), llmsTxt(null));
});

test('a footnote is not read as a link definition', () => {
  // pine.md's footnotes open `[^name]: [Text](https://…)`; read as a definition, the text became a GitHub path.
  const out = twin('docs/indicators/pine.md', SITE);
  assert.match(out, /^\[\^alerts\]: \[Alerts\]\(https:\/\/www\.tradingview\.com\//m);
  assert.doesNotMatch(out, /blob\/main\/\S*\[/);
});

test("the landing's Try it has a tab and a panel per recipe of the index that saves an output", () => {
  const saves = (repoPath: string) => {
    const capture = path.join(REPO, 'docs/cookbook/examples', path.posix.basename(repoPath, '.md'), 'capture.json');
    return Object.keys(JSON.parse(fs.readFileSync(capture, 'utf8')).outputs).some((f) => f === 'shot.png' || f.endsWith('.json'));
  };
  const recipes = nav()
    .flatMap((t) => t.groups.flatMap((g) => g.items))
    .filter((i) => /^docs\/cookbook\/(?!README)/.test(i.repoPath) && saves(i.repoPath));
  assert.ok(recipes.length > 0);
  // The build minifies attributes unquoted where it can.
  const landing = read('index.html').replaceAll('"', '');
  for (const { repoPath } of recipes) {
    const slug = path.posix.basename(repoPath, '.md');
    assert.ok(landing.includes(`role=tab id=try-${slug} `), slug);
    assert.ok(landing.includes(`role=tabpanel aria-labelledby=try-${slug}-label`), slug);
  }
});
