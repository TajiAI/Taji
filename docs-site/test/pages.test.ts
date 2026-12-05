import assert from 'node:assert/strict';
import test from 'node:test';
import { SERVED, index, nav, pages, route, sidebars, title } from '../lib/pages.ts';
import type { Item } from '../lib/pages.ts';

test('route, by tree', () => {
  const cases: [string, string | null][] = [
    ['docs/README.md', '/'],
    ['docs/guide/agent.md', '/guide/agent/'],
    ['docs/indicators/README.md', '/indicators/'],
    ['docs/plugins/README.md', '/plugins/'],
    ['docs/reference/coverage/README.md', '/reference/coverage/'],
    ['docs/internal/vision.md', null],
    ['docs/specs/docs-found-gaps.md', null],
    ['docs/guide/figure.png', null],
    ['plugins/alpaca/README.md', '/catalog/alpaca/'],
    ['plugins/alpaca/ARCHITECTURE.md', '/catalog/alpaca/architecture/'],
    ['plugins/alpaca/src/lib.rs', null],
    ['plugins/alpaca/docs/deep.md', null],
    ['agent/skills/taji/SKILL.md', '/skill/'],
    ['agent/skills/taji/references/pine.md', '/skill/references/pine/'],
    ['agent/skills/taji/references/taji.d.ts', null],
    ['AGENTS.md', null],
    ['README.md', null],
  ];
  for (const [p, want] of cases) assert.equal(route(p), want, p);
});

test('title drops backticks and frontmatter', () => {
  assert.equal(title('docs/reference/configuration.md').includes('`'), false);
  assert.match(title('agent/skills/taji/SKILL.md'), /\S/);
});

const head = '# Taji documentation\n\nIntro.\n\n';

test('index parses tabs, groups and bullets', () => {
  const tabs = index(
    `${head}## One\n\nAbout one.\n\n- [A](a.md): First.\n- [B](../agent/b.md)\n\n### G\n\n- [C](c/d.md): Third.\n\n## Prose\n\nNo bullets.\n`,
  );
  assert.deepEqual(tabs, [
    {
      label: 'One',
      description: 'About one.',
      groups: [
        {
          label: null,
          items: [
            { repoPath: 'docs/a.md', label: 'A', description: 'First.' },
            { repoPath: 'agent/b.md', label: 'B' },
          ],
        },
        { label: 'G', items: [{ repoPath: 'docs/c/d.md', label: 'C', description: 'Third.' }] },
      ],
    },
  ]);
});

test('index throws on a malformed bullet, naming the line', () => {
  for (const bad of ['- A (a.md)', '- [A](a.md) First.', '- [A](a.md):First.', '- [A]()']) {
    assert.throws(() => index(`${head}## One\n\nAbout.\n\n${bad}\n`), /docs\/README\.md:9:/, bad);
  }
});

test('index throws on a page listed twice', () => {
  const src = `${head}## One\n\nAbout.\n\n- [A](a.md)\n\n## Two\n\nAbout.\n\n- [A again](./a.md)\n`;
  assert.throws(() => index(src), /docs\/README\.md:15: docs\/a\.md listed twice \(first at line 9\)/);
});

test('the real index parses and every tab has a description', () => {
  const tabs = index();
  assert.ok(tabs.length > 0);
  for (const t of tabs) assert.ok(t.description, t.label);
});

const flat = (items: Item[]): string[] => items.flatMap((i) => [i.repoPath, ...flat(i.children ?? [])]);

test('nav places every page of pages() exactly once', () => {
  const placed = nav().flatMap((t) => t.groups.flatMap((g) => flat(g.items)));
  const rendered = new Set(pages());
  const doubled = placed.filter((p, i) => placed.indexOf(p) !== i);
  assert.deepEqual(doubled, []);
  assert.deepEqual(
    [...rendered].filter((p) => !placed.includes(p)),
    [],
  );
  assert.deepEqual(
    placed.filter((p) => route(p) !== null && !SERVED[p] && !rendered.has(p)),
    [],
  );
});

test('nav gives sections and plugins their children', () => {
  const items = nav().flatMap((t) => t.groups.flatMap((g) => g.items));
  const kids = (p: string) => items.find((i) => i.repoPath === p)?.children?.map((c) => c.repoPath) ?? [];
  assert.ok(kids('docs/reference/coverage/README.md').length > 0);
  assert.deepEqual(kids('plugins/alpaca/README.md'), ['plugins/alpaca/ARCHITECTURE.md']);
});

test('nav keeps skill pages listed elsewhere where they are', () => {
  const tabOf = (p: string) => nav().find((t) => t.groups.some((g) => flat(g.items).includes(p)))?.label;
  assert.equal(tabOf('agent/skills/taji/references/indicators.md'), 'Indicators');
  assert.equal(tabOf('agent/skills/taji/references/data.md'), 'Build with AI');
});

test('sidebars: docs of the tree, links to the others', () => {
  const sb = sidebars('catalog');
  assert.deepEqual(Object.keys(sb), nav().map((t) => t.label.toLowerCase().replace(/ /g, '-')));
  const plugins = JSON.stringify(sb['plugins']);
  assert.match(plugins, /"type":"doc","id":"alpaca\/README"/);
  assert.match(plugins, /"type":"link","label":"Manifest","href":"\/plugins\/manifest\/"/);
  const types = JSON.stringify(sidebars('default')['indicators']);
  assert.match(types, /"label":"Types","href":"https:\/\/github\.com\/TajiAI\/Taji\/blob\/main\/agent\/skills\/taji\/references\/taji\.d\.ts"/);
  assert.match(types, /"type":"doc","id":"indicators\/README"/);
});

test('sidebars: a category in another tree opens with an Overview link', () => {
  const coverage = JSON.stringify(sidebars('skill')['reference']);
  assert.match(coverage, /"label":"Overview","href":"\/reference\/coverage\/"/);
});

test('the API tab opens the reference built from the OpenAPI document', () => {
  assert.equal(route('schema/wire.json'), '/api/reference/');
  assert.match(JSON.stringify(sidebars('default')['api']), /"type":"link","label":"API reference","href":"\/api\/reference\/"/);
  assert.equal(SERVED['schema/wire.json'].file, '/wire.json');
});
