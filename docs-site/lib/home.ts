import fs from 'node:fs';
import path from 'node:path';
import { REPO, route, slug } from './pages.ts';
import { recipes } from './recipes.ts';

export type Theme = { title: string; claim: string; to: string };

const PAGE = 'docs/guide/what-is-taji.md';
const SECTION = '## What can Taji do?';

// The home's lead and themes: the capabilities section of What is Taji, so no claim is written twice.
export function capabilities(source?: string): { lead: string; themes: Theme[] } {
  const lines = (source ?? fs.readFileSync(path.join(REPO, PAGE), 'utf8')).split('\n');
  const start = lines.indexOf(SECTION);
  if (start < 0) throw new Error(`${PAGE}: no "${SECTION}"`);
  const end = lines.findIndex((l, i) => i > start && l.startsWith('## '));
  const body = lines.slice(start + 1, end < 0 ? undefined : end);
  const firstLine = (from: number) => body.slice(from).find((l) => l.trim())?.trim();

  const lead = firstLine(0);
  if (!lead || lead.startsWith('#')) throw new Error(`${PAGE}: "${SECTION}" has no lead line`);
  const to = route(PAGE) as string;
  const themes = body.flatMap((l, i) => {
    if (!l.startsWith('### ')) return [];
    const title = l.slice(4).trim();
    const claim = firstLine(i + 1);
    if (!claim || claim.startsWith('#')) throw new Error(`${PAGE}: "### ${title}" has no claim line`);
    return [{ title, claim, to: `${to}#${slug(title)}` }];
  });
  if (themes.length === 0) throw new Error(`${PAGE}: "${SECTION}" holds no "### " theme`);
  return { lead, themes };
}

export function counts(): { indicators: number; plugins: number; recipes: number } {
  const manifest = fs.readFileSync(path.join(REPO, 'plugins/indicators/taji-plugin.toml'), 'utf8');
  return {
    indicators: manifest.split('\n').filter((l) => l.trim() === '[[kernel.indicators]]').length,
    plugins: fs.globSync('*/README.md', { cwd: path.join(REPO, 'plugins') }).length,
    recipes: recipes().length,
  };
}

export type Provider = { id: string; name: string; about: string; free: boolean; mark: string | null; to: string };
export const PROVIDER_GROUPS = ['Brokerages', 'Data providers'] as const;

// Each shipped brokerage and data provider, from its own manifest: the Connections group it links under
// (a free source with no link is a data provider), its name, mark and the first clause of its about.
export function providers(): Record<(typeof PROVIDER_GROUPS)[number], Provider[]> {
  const out = { Brokerages: [] as Provider[], 'Data providers': [] as Provider[] };
  for (const file of fs.globSync('*/taji-plugin.toml', { cwd: path.join(REPO, 'plugins') }).sort()) {
    const id = path.dirname(file);
    const text = fs.readFileSync(path.join(REPO, 'plugins', file), 'utf8');
    const head = text.split(/^\[/m)[0];
    const str = (key: string, from = head) => {
      const m = new RegExp(`^${key} = (".*")$`, 'm').exec(from);
      return m ? (JSON.parse(m[1]) as string) : null;
    };
    const free = /^free = true$/m.test(head);
    const group = str('group', text) ?? (free ? 'Data providers' : null);
    if (group !== 'Brokerages' && group !== 'Data providers') continue;
    const to = route(`plugins/${id}/README.md`);
    const name = str('name');
    const about = str('about');
    if (!to || !name || !about) throw new Error(`plugins/${id}: a ${group} plugin needs a name, an about and a README.md`);
    const markFile = /^mark = \{ file = "(.+)" \}$/m.exec(head)?.[1];
    const mark = markFile
      ? `data:image/svg+xml;base64,${fs.readFileSync(path.join(REPO, 'plugins', id, markFile)).toString('base64')}`
      : null;
    out[group].push({ id, name, about: about.split(':')[0].replace(/\.$/, ''), free, mark, to });
  }
  for (const g of PROVIDER_GROUPS) out[g].sort((a, b) => a.name.localeCompare(b.name));
  return out;
}

export type Feature = { id: string; name: string; summary: string; needs: string; to: string };

// Taji's own feature plugins (`plugins/taji-*`), each from its README: the title, the first sentence,
// and the first line under "## What it needs".
export function features(): Feature[] {
  return fs
    .globSync('taji-*/README.md', { cwd: path.join(REPO, 'plugins') })
    .sort()
    .map((file) => {
      const id = path.dirname(file);
      const lines = fs.readFileSync(path.join(REPO, 'plugins', file), 'utf8').split('\n');
      const after = (i: number) => lines.slice(i + 1).find((l) => l.trim())?.trim();
      const name = lines[0].replace(/^# /, '');
      const summary = after(0)?.split(/(?<=\.) /)[0];
      const needs = after(lines.indexOf('## What it needs'));
      const to = route(`plugins/${id}/README.md`);
      if (!summary || !to || !needs || lines.indexOf('## What it needs') < 0) {
        throw new Error(`plugins/${file}: a feature plugin opens with a sentence and has a "## What it needs" line`);
      }
      return { id, name, summary, needs, to };
    });
}
