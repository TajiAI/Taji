import fs from 'node:fs';
import path from 'node:path';
import type { LoadContext, Plugin } from '@docusaurus/types';
import type { Item } from './pages.ts';
import { GITHUB, REPO, SERVED, nav, route, title } from './pages.ts';

const RAW = 'https://raw.githubusercontent.com/TajiAI/Taji/main/';
const NOT_RELATIVE = /^([a-z][a-z0-9+.-]*:|#|\/)/i;
export const TYPES = 'agent/skills/taji/references/taji.d.ts';

const BLURB =
  'The open source operating system for trading, built for you and your agent, and AI-pilled: your agent reads and acts on everything you can, over the same API. One local Rust process, the kernel, owns all state; the window and your agent (over MCP) are its two clients on one loopback wire. The kernel computes every figure with trading meaning, indicators included, and clients draw what it serves.';
const GUIDE =
  "An agent driving Taji starts at the skill; one writing an indicator reads the indicator section, then the skill's indicator reference and its types.";

function twinUrl(repoPath: string, site: string): string | null {
  if (SERVED[repoPath]) return site + SERVED[repoPath].file;
  const r = route(repoPath);
  if (r === null) return null;
  return r === '/' ? `${site}/llms.txt` : `${site}${r.slice(0, -1)}.md`;
}

function absolute(url: string, from: string, site: string, image: boolean): string {
  if (NOT_RELATIVE.test(url)) return url;
  const hash = url.indexOf('#');
  const file = hash < 0 ? url : url.slice(0, hash);
  const fragment = hash < 0 ? '' : url.slice(hash);
  const target = path.posix.join(path.posix.dirname(from), decodeURI(file));
  const base = image ? RAW + target : (twinUrl(target, site) ?? GITHUB + target);
  return base + fragment;
}

function rewriteLine(line: string, from: string, site: string): string {
  const masked = line.replace(/`+[^`]*`+/g, (code) => '\0'.repeat(code.length));
  const edits: { at: number; url: string; image: boolean }[] = [];
  for (const m of masked.matchAll(/\]\(([^)\s]+)/g)) {
    let depth = 1;
    let open = m.index - 1;
    for (; open >= 0 && depth > 0; open--) {
      if (masked[open] === ']') depth++;
      else if (masked[open] === '[') depth--;
    }
    edits.push({ at: m.index + 2, url: m[1], image: depth === 0 && masked[open] === '!' });
  }
  const def = /^( {0,3}\[(?!\^)[^\]]+\]:\s*)(\S+)/.exec(masked);
  if (def) edits.push({ at: def[1].length, url: def[2], image: false });
  let out = line;
  for (const e of edits.sort((a, b) => b.at - a.at)) {
    out = out.slice(0, e.at) + absolute(e.url, from, site, e.image) + out.slice(e.at + e.url.length);
  }
  return out;
}

export function twin(repoPath: string, site: string): string {
  const lines = fs.readFileSync(path.join(REPO, repoPath), 'utf8').split('\n');
  const body = lines[0] === '---' && lines.indexOf('---', 1) > 0 ? lines.slice(lines.indexOf('---', 1) + 1) : lines;
  let fence: string | null = null;
  const out = body.map((line) => {
    const marker = /^ {0,3}(```+|~~~+)/.exec(line)?.[1][0];
    if (marker) fence = fence === null ? marker : fence === marker ? null : fence;
    return marker || fence !== null ? line : rewriteLine(line, repoPath, site);
  });
  return `> Every Taji docs page as Markdown: ${site}/llms.txt\n\n${out.join('\n').replace(/^\n+/, '')}`;
}

const flat = (items: Item[]): Item[] => items.flatMap((i) => [i, ...flat(i.children ?? [])]);

export function llmsTxt(site: string | null): string {
  const out = ['# Taji', '', `> ${BLURB}`, ''];
  out.push(site === null ? `Links are relative to the repository root. ${GUIDE}` : GUIDE);
  for (const tab of nav()) {
    // Served beside the pages, the types are listed before Optional, which stays last.
    if (site !== null && tab.label === 'Contribute') {
      out.push('', '## Type definitions', '', `- [Indicator types](${site}/taji.d.ts): the \`@taji/indicators\` module an indicator imports.`);
    }
    out.push('', `## ${tab.label === 'Contribute' ? 'Optional' : tab.label}`, '');
    if (tab.description) out.push(tab.description, '');
    for (const item of flat(tab.groups.flatMap((g) => g.items))) {
      const url = site === null ? item.repoPath : (twinUrl(item.repoPath, site) ?? GITHUB + item.repoPath);
      const description = item.description ? `: ${item.description}` : '';
      out.push(`- [${item.label ?? title(item.repoPath)}](${url})${description}`);
    }
  }
  return `${out.join('\n')}\n`;
}

export function llmsFull(site: string): string {
  const pages = nav().flatMap((t) => flat(t.groups.flatMap((g) => g.items)).map((i) => i.repoPath));
  return pages
    .flatMap((p) => {
      const url = SERVED[p] ? null : twinUrl(p, site);
      return url ? [`<!-- ${url} -->\n\n${twin(p, site)}`] : [];
    })
    .join('\n\n');
}

type DocsContent = { loadedVersions: { docs: { permalink: string; source: string }[] }[] };

export default function aiFiles({ siteDir }: LoadContext): Plugin {
  return {
    name: 'taji-ai-files',
    async postBuild({ siteConfig, outDir, plugins }) {
      const site = siteConfig.url.replace(/\/$/, '') + siteConfig.baseUrl.replace(/\/$/, '');
      for (const plugin of plugins) {
        if (plugin.name !== 'docusaurus-plugin-content-docs') continue;
        for (const version of (plugin.content as DocsContent).loadedVersions) {
          for (const doc of version.docs) {
            const repoPath = path.relative(REPO, path.resolve(siteDir, doc.source.replace(/^@site\//, ''))).split(path.sep).join('/');
            const expected = route(repoPath);
            if (doc.permalink.replace(/\/$/, '') !== siteConfig.baseUrl.replace(/\/$/, '') + expected?.slice(0, -1)) {
              throw new Error(`${repoPath}: Docusaurus serves ${doc.permalink}, route() says ${expected}`);
            }
            const file = path.join(outDir, `${expected?.slice(0, -1)}.md`);
            fs.mkdirSync(path.dirname(file), { recursive: true });
            fs.writeFileSync(file, twin(repoPath, site));
          }
        }
      }
      fs.copyFileSync(path.join(REPO, TYPES), path.join(outDir, 'taji.d.ts'));
      fs.writeFileSync(path.join(outDir, 'llms.txt'), llmsTxt(site));
      fs.writeFileSync(path.join(outDir, 'llms-full.txt'), llmsFull(site));
    },
  };
}

if (process.argv.includes('--root')) fs.writeFileSync(path.join(REPO, 'llms.txt'), llmsTxt(null));
