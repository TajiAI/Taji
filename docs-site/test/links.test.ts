import assert from 'node:assert/strict';
import path from 'node:path';
import test from 'node:test';
import links from '../lib/links.ts';
import { GITHUB, REPO } from '../lib/pages.ts';

function run(from: string, url: string): string {
  const link = { type: 'link', url, children: [{ type: 'text' }] };
  const tree = { type: 'root', children: [{ type: 'paragraph', children: [link] }] };
  links()(tree, { path: path.join(REPO, from) });
  return link.url;
}

test('a link in the same tree', () => {
  assert.equal(run('docs/guide/agent.md', 'install.md'), '/guide/install/');
  assert.equal(run('docs/guide/agent.md', '../plugins/README.md'), '/plugins/');
});

test('a link across trees', () => {
  assert.equal(run('docs/guide/agent.md', '../../agent/skills/taji/SKILL.md'), '/skill/');
  assert.equal(
    run('docs/guide/agent.md', '../../agent/skills/taji/references/orders.md'),
    '/skill/references/orders/',
  );
  assert.equal(run('docs/guide/agent.md', '../../plugins/alpaca/README.md'), '/catalog/alpaca/');
  assert.equal(
    run('plugins/alpaca/README.md', 'ARCHITECTURE.md'),
    '/catalog/alpaca/architecture/',
  );
  assert.equal(run('plugins/alpaca/README.md', '../../docs/plugins/provider.md'), '/plugins/provider/');
});

test('a link out of the trees goes to GitHub', () => {
  const p = 'engine/crates/taji/src/wire/mod.rs';
  assert.equal(run('docs/reference/wire.md', `../../${p}`), GITHUB + p);
  assert.equal(run('docs/guide/agent.md', '../internal/vision.md'), GITHUB + 'docs/internal/vision.md');
});

test('a fragment is kept', () => {
  assert.equal(run('docs/guide/agent.md', 'install.md#linux'), '/guide/install/#linux');
  assert.equal(
    run('docs/reference/wire.md', '../../engine/crates/taji/src/wire/mod.rs#L10'),
    `${GITHUB}engine/crates/taji/src/wire/mod.rs#L10`,
  );
});

test('absolute URLs, mailto, root paths and bare fragments are left alone', () => {
  for (const url of ['https://example.com/a.md', 'mailto:a@b.c', '/guide/install/', '#top']) {
    assert.equal(run('docs/guide/agent.md', url), url);
  }
});

test('definitions are rewritten, images are not', () => {
  const def = { type: 'definition', url: 'install.md' };
  const img = { type: 'image', url: 'figure.png' };
  const tree = { type: 'root', children: [def, { type: 'paragraph', children: [img] }] };
  links()(tree, { path: path.join(REPO, 'docs/guide/agent.md') });
  assert.equal(def.url, '/guide/install/');
  assert.equal(img.url, 'figure.png');
});
