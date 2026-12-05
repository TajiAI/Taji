import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
// @ts-expect-error github-slugger 1.5.0, the version Docusaurus resolves, ships no types
import GithubSlugger from 'github-slugger';
import { capabilities, counts, features, providers } from '../lib/home.ts';
import { REPO } from '../lib/pages.ts';

const FIXTURE = `# What is Taji

## What can Taji do?

The lead.

### Private and secure

Nothing leaves.

- A bullet.

### AI-native
Your agent reaches it.

## Who is Taji for?

### Not a theme

Outside the section.
`;

test('a fixture parses to its lead, titles, claims and anchors', () => {
  assert.deepEqual(capabilities(FIXTURE), {
    lead: 'The lead.',
    themes: [
      { title: 'Private and secure', claim: 'Nothing leaves.', to: '/guide/what-is-taji/#private-and-secure' },
      { title: 'AI-native', claim: 'Your agent reaches it.', to: '/guide/what-is-taji/#ai-native' },
    ],
  });
});

test('What is Taji yields a lead and the nine themes, each linking its heading', () => {
  const { lead, themes } = capabilities();
  assert.ok(lead);
  assert.deepEqual(
    themes.map((t) => t.title),
    ['Customizable', 'Extensible', 'Open', 'AI-native', 'Fast', 'Private and secure', 'Your data and accounts', 'Indicators', 'Automation'],
  );
  for (const t of themes) {
    assert.ok(t.claim, t.title);
    assert.equal(t.to, `/guide/what-is-taji/#${new GithubSlugger().slug(t.title)}`);
  }
});

test('a missing section, lead or claim throws, naming it', () => {
  assert.throws(() => capabilities('# What is Taji\n\n## Who is Taji for?\n'), /no "## What can Taji do\?"/);
  assert.throws(() => capabilities('## What can Taji do?\n\n### Fast\n\nQuick.\n'), /has no lead line/);
  assert.throws(() => capabilities('## What can Taji do?\n\nThe lead.\n\n### Fast\n\n### Open\n\nFree.\n'), /"### Fast" has no claim line/);
  assert.throws(() => capabilities('## What can Taji do?\n\nThe lead.\n\n## Next\n'), /holds no "### " theme/);
});

test('each count is a positive integer read from the repo', () => {
  const c = counts();
  for (const [name, n] of Object.entries(c)) assert.ok(Number.isInteger(n) && n > 0, `${name}: ${n}`);
  const manifest = fs.readFileSync(path.join(REPO, 'plugins/indicators/taji-plugin.toml'), 'utf8');
  assert.equal(c.indicators, manifest.match(/^\[\[kernel\.indicators\]\]$/gm)?.length);
});

test('providers: each brokerage and data provider from its manifest, linked to its catalog page', () => {
  const p = providers();
  const names = (g: keyof typeof p) => p[g].map((x) => x.name);
  assert.ok(names('Brokerages').includes('Schwab'));
  assert.ok(names('Data providers').includes('Databento'));
  assert.ok(p['Data providers'].find((x) => x.id === 'yahoo')?.free, 'a free source with no link is a data provider');
  assert.ok(!Object.values(p).flat().some((x) => x.id === 'slack'), 'a channel is not a provider');
  for (const x of Object.values(p).flat()) assert.match(x.to, /^\/catalog\//);
});

test('features: every taji-* plugin with its opening sentence and what it needs', () => {
  const f = features();
  assert.deepEqual(f.map((x) => x.id), ['taji-darkpool', 'taji-gex', 'taji-orderflow', 'taji-sectors']);
  for (const x of f) {
    assert.match(x.summary, /\.$/);
    assert.ok(x.needs.length > 0);
    assert.match(x.to, /^\/catalog\/taji-/);
  }
});
