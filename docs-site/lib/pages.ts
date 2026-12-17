import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
export const GITHUB = 'https://github.com/TajiAI/Taji/blob/main/';

export type Tree = {
  id: 'default' | 'catalog' | 'skill';
  dir: string;
  base: string;
  include: string[];
  exclude: string[];
  tab?: string;
  group?: string;
};
export type Item = { repoPath: string; label?: string; description?: string; children?: Item[] };
export type Tab = {
  label: string;
  description: string;
  groups: { label: string | null; items: Item[] }[];
};

export const TREES: Tree[] = [
  {
    id: 'default',
    dir: 'docs',
    base: '/',
    include: ['**/*.md'],
    exclude: ['README.md', 'decisions/**', 'internal/**', 'specs/**', '**/examples/**'],
  },
  {
    id: 'catalog',
    dir: 'plugins',
    base: '/catalog',
    include: ['*/README.md', '*/ARCHITECTURE.md'],
    exclude: [],
    tab: 'Plugins',
    group: 'Catalog',
  },
  {
    id: 'skill',
    dir: 'agent/skills/taji',
    base: '/skill',
    include: ['**/*.md'],
    exclude: ['playbooks/**'],
    tab: 'Build with AI',
    group: 'The Taji skill',
  },
];

const INDEX = 'docs/README.md';

function treeOf(repoPath: string): { tree: Tree; rel: string } | null {
  for (const tree of TREES) {
    if (!repoPath.startsWith(`${tree.dir}/`)) continue;
    const rel = repoPath.slice(tree.dir.length + 1);
    const hit = (globs: string[]) => globs.some((g) => path.posix.matchesGlob(rel, g));
    if (hit(tree.include) && !hit(tree.exclude)) return { tree, rel };
  }
  return null;
}

// A repo file the site serves as something other than a page: its route and the file an agent reads instead of a twin.
export const SERVED: Record<string, { route: string; file: string }> = {
  'schema/wire.json': { route: '/api/reference/', file: '/wire.json' },
};

// The API reference's anchor per area, in order: Scalar's `tag/<slug>` of each tag of the wire's OpenAPI document.
export function areaAnchors(): { name: string; anchor: string; description: string }[] {
  const tags = JSON.parse(fs.readFileSync(path.join(REPO, 'schema/wire.json'), 'utf8')).tags as { name: string; description: string }[];
  return tags.map((t) => ({ ...t, anchor: `tag/${t.name.toLowerCase().replaceAll(' ', '-')}` }));
}

export function route(repoPath: string): string | null {
  if (repoPath === INDEX) return '/';
  if (SERVED[repoPath]) return SERVED[repoPath].route;
  const found = treeOf(repoPath);
  if (!found) return null;
  const { tree, rel } = found;
  const parts = rel.slice(0, -'.md'.length).split('/');
  const last = parts[parts.length - 1];
  if (last === 'README' || (last === 'SKILL' && parts.length === 1)) parts.pop();
  else if (last === 'ARCHITECTURE') parts[parts.length - 1] = 'architecture';
  return `${tree.base.replace(/\/$/, '')}/${parts.map((p) => `${p}/`).join('')}`;
}

export function pages(): string[] {
  const found = new Set<string>();
  for (const tree of TREES) {
    const cwd = path.join(REPO, tree.dir);
    for (const rel of fs.globSync(tree.include, { cwd })) {
      const repoPath = `${tree.dir}/${rel.split(path.sep).join('/')}`;
      if (treeOf(repoPath)) found.add(repoPath);
    }
  }
  return [...found].sort();
}

export function title(repoPath: string): string {
  let inFence = false;
  const lines = fs.readFileSync(path.join(REPO, repoPath), 'utf8').split('\n');
  let i = 0;
  if (lines[0] === '---') {
    const end = lines.indexOf('---', 1);
    if (end > 0) i = end + 1;
  }
  for (; i < lines.length; i++) {
    if (lines[i].startsWith('```')) inFence = !inFence;
    else if (!inFence && lines[i].startsWith('# ')) return lines[i].slice(2).replaceAll('`', '').trim();
  }
  throw new Error(`${repoPath}: no "# " title`);
}

const BULLET = /^- \[([^\]]+)\]\(([^)\s]+)\)(?:: (.+))?$/;

export function index(source?: string): Tab[] {
  const text = source ?? fs.readFileSync(path.join(REPO, INDEX), 'utf8');
  const tabs: Tab[] = [];
  const seen = new Map<string, number>();
  let tab: Tab | null = null;
  let group: Tab['groups'][number] | null = null;
  let describing = false;
  for (const [n, line] of text.split('\n').entries()) {
    const at = `${INDEX}:${n + 1}`;
    if (line.startsWith('## ')) {
      tab = { label: line.slice(3).trim(), description: '', groups: [] };
      tabs.push(tab);
      group = null;
      describing = true;
    } else if (!tab) {
      continue;
    } else if (line.startsWith('### ')) {
      group = { label: line.slice(4).trim(), items: [] };
      tab.groups.push(group);
      describing = false;
    } else if (/^\s*[-*] /.test(line)) {
      const m = BULLET.exec(line);
      if (!m) throw new Error(`${at}: not "- [Label](path)" or "- [Label](path): description.": ${line}`);
      const repoPath = path.posix.join('docs', m[2]);
      const first = seen.get(repoPath);
      if (first !== undefined) throw new Error(`${at}: ${repoPath} listed twice (first at line ${first})`);
      seen.set(repoPath, n + 1);
      if (!group) {
        group = { label: null, items: [] };
        tab.groups.push(group);
      }
      describing = false;
      group.items.push({ repoPath, label: m[1], ...(m[3] && { description: m[3] }) });
    } else if (describing && line.trim()) {
      tab.description = `${tab.description} ${line.trim()}`.trim();
    }
  }
  return tabs.filter((t) => t.groups.some((g) => g.items.length > 0));
}

const dirOf = (p: string) => path.posix.dirname(p);
const isReadme = (p: string) => path.posix.basename(p) === 'README.md';

export function nav(): Tab[] {
  const tabs = index();
  const all = pages();
  const listed = new Set(tabs.flatMap((t) => t.groups.flatMap((g) => g.items.map((i) => i.repoPath))));
  const unlisted = new Set(all.filter((p) => !listed.has(p)));

  const adopt = (item: Item) => {
    const kids = [...unlisted].filter((p) => dirOf(p) === dirOf(item.repoPath));
    if (kids.length === 0) return;
    for (const k of kids) unlisted.delete(k);
    item.children = kids.map((repoPath) => ({ repoPath }));
  };

  for (const t of tabs) for (const g of t.groups) for (const i of g.items) if (isReadme(i.repoPath)) adopt(i);

  for (const tree of TREES) {
    if (!tree.tab) continue;
    const rest = [...unlisted].filter((p) => treeOf(p)?.tree === tree);
    if (rest.length === 0) continue;
    const t = tabs.find((x) => x.label === tree.tab);
    if (!t) throw new Error(`${tree.tab}: tab missing from ${INDEX}`);
    let g = t.groups.find((x) => x.label === tree.group);
    if (!g) {
      g = { label: tree.group ?? null, items: [] };
      t.groups.push(g);
    }
    const added: Item[] = [];
    for (const p of [...rest.filter(isReadme), ...rest.filter((x) => !isReadme(x))]) {
      if (!unlisted.has(p)) continue;
      unlisted.delete(p);
      const item: Item = { repoPath: p };
      if (isReadme(p)) adopt(item);
      added.push(item);
    }
    g.items.push(...added.sort((a, b) => a.repoPath.localeCompare(b.repoPath)));
  }

  if (unlisted.size > 0) {
    throw new Error(`page left in no tab: ${[...unlisted].join(', ')}`);
  }
  return tabs;
}

export const slug = (label: string) => label.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '');

export function sidebars(treeId: Tree['id']): Record<string, unknown[]> {
  const link = (item: Item, label = item.label ?? title(item.repoPath)) => ({
    type: 'link',
    label,
    href: route(item.repoPath) ?? GITHUB + item.repoPath,
  });
  const own = (item: Item) => treeOf(item.repoPath)?.tree.id === treeId;
  const docId = (item: Item) => (treeOf(item.repoPath) as { rel: string }).rel.slice(0, -'.md'.length);

  const convert = (item: Item): unknown => {
    const label = item.label ?? title(item.repoPath);
    if (!item.children) return own(item) ? { type: 'doc', id: docId(item) } : link(item);
    const kids = item.children.map(convert);
    return own(item)
      ? { type: 'category', label, collapsed: true, link: { type: 'doc', id: docId(item) }, items: kids }
      : { type: 'category', label, collapsed: true, items: [link(item, 'Overview'), ...kids] };
  };

  const out: Record<string, unknown[]> = {};
  for (const t of nav()) {
    out[slug(t.label)] = t.groups.flatMap((g) => {
      const items = g.items.map(convert);
      return g.label === null ? items : [{ type: 'category', label: g.label, collapsed: false, items }];
    });
  }
  return out;
}
