import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
// @ts-expect-error github-slugger 1.5.0, the version Docusaurus resolves, ships no types
import GithubSlugger from 'github-slugger';
import { REPO, areaAnchors, pages } from '../lib/pages.ts';

const LANDING = 'docs/README.md';
const WIRE = 'schema/wire.json';
const read = (repoPath: string) => fs.readFileSync(path.join(REPO, repoPath), 'utf8');

// Outside fenced code, each line with its inline code spans blanked.
function prose(source: string): string[] {
  let fence = '';
  const out: string[] = [];
  for (const line of source.split('\n')) {
    const m = /^\s*(`{3,}|~{3,})/.exec(line);
    if (fence) {
      if (m && m[1][0] === fence[0] && m[1].length >= fence.length) fence = '';
    } else if (m) {
      fence = m[1];
    } else {
      out.push(line);
    }
  }
  return out;
}

// A tag's removal can join the text around it into a new tag (`<<b>i>`): repeat until none is left.
function dropTags(text: string): string {
  let out = text;
  for (let prev = ''; prev !== out; ) {
    prev = out;
    out = out.replace(/<[^>]+>/g, '');
  }
  return out;
}

// Docusaurus's heading ids: @docusaurus/mdx-loader lib/remark/headings/index.js. An explicit `{#id}` or
// `<!-- #id -->` is the id as written; any other is github-slugger of the heading's plain text, numbered on repeats.
function headingIds(repoPath: string): Set<string> {
  const slugger = new GithubSlugger();
  const ids = new Set<string>();
  for (const line of prose(read(repoPath))) {
    const m = /^ {0,3}#{1,6}[ \t]+(.*?)(?:[ \t]+#+)?[ \t]*$/.exec(line);
    if (!m) continue;
    const explicit = /(?:\{#([^}\s]+)\}|<!--\s*#(\S+?)[\s]*-->)\s*$/.exec(m[1]);
    if (explicit) {
      ids.add(explicit[1] ?? explicit[2]);
      continue;
    }
    const text = m[1]
      .replace(/!?\[([^\]]*)\]\([^)]*\)/g, '$1')
      .split(/(`[^`]*`)/)
      .map((part, i) => (i % 2 ? part.slice(1, -1) : dropTags(part)))
      .join('')
      .replace(/(^|[^\w])(\*{1,2}|_{1,2}|~~)(?=\S)(.+?)\2(?!\w)/g, '$1$3')
      .replace(/\\(.)/g, '$1');
    ids.add(slugger.slug(text));
  }
  return ids;
}

// The landing is src/pages/index.tsx, not its Markdown: its anchors are the ids written there.
function landingIds(): Set<string> {
  const tsx = fs.readFileSync(path.join(REPO, 'docs-site', 'src', 'pages', 'index.tsx'), 'utf8');
  return new Set([...tsx.matchAll(/\bid="([^"]+)"/g)].map((m) => m[1]));
}

function fragmentLinks(repoPath: string): string[] {
  const urls: string[] = [];
  for (const line of prose(read(repoPath))) {
    const bare = line.replace(/`[^`]*`/g, '');
    for (const m of bare.matchAll(/\]\(<?([^)\s>]+)/g)) urls.push(m[1]);
    const def = /^\s*\[[^\]]+\]:\s*<?(\S+?)>?(?:\s|$)/.exec(bare);
    if (def) urls.push(def[1]);
  }
  return urls.filter((u) => u.includes('#') && !/^([a-z][a-z0-9+.-]*:|\/)/i.test(u));
}

test('every fragment a page links is a heading id on the page it links', () => {
  const served = new Set(pages());
  const cache = new Map<string, Set<string>>();
  const idsOf = (p: string) => {
    if (!cache.has(p)) cache.set(p, p === LANDING ? landingIds() : p === WIRE ? new Set(areaAnchors().map((a) => a.anchor)) : headingIds(p));
    return cache.get(p) as Set<string>;
  };
  const broken: string[] = [];
  for (const from of pages()) {
    for (const url of fragmentLinks(from)) {
      const hash = url.indexOf('#');
      const file = url.slice(0, hash);
      const fragment = decodeURIComponent(url.slice(hash + 1));
      if (!fragment) continue;
      const target = file ? path.posix.join(path.posix.dirname(from), decodeURI(file)) : from;
      if (!served.has(target) && target !== LANDING && target !== WIRE) continue;
      if (!idsOf(target).has(fragment)) broken.push(`${from}: ${url}`);
    }
  }
  assert.deepEqual(broken, []);
});

test('the API overview lists every area of the reference, in order, each with its description', () => {
  const rows = [...read('docs/api/README.md').matchAll(/^\| \[([^\]]+)\]\(\.\.\/\.\.\/schema\/wire\.json#([^)]+)\) \| (.+) \|$/gm)];
  assert.deepEqual(
    rows.map((m) => [m[1], m[2], m[3]]),
    areaAnchors().map((a) => [a.name, a.anchor, a.description.split('\n\n')[0]]),
  );
});
