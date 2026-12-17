import fs from 'node:fs';
import path from 'node:path';
import type { Config, PostCssOptions } from '@docusaurus/types';
import type { Item } from './lib/pages.ts';
import { GITHUB, REPO, TREES, areaAnchors, nav, route, title } from './lib/pages.ts';
import links from './lib/links.ts';
import aiFiles from './lib/ai-files.ts';
import recipes from './lib/recipes.ts';
import { capabilities, counts, features, providers } from './lib/home.ts';
import alerts from 'remark-github-admonitions-to-directives';
import tabBlocks from 'docusaurus-remark-plugin-tab-blocks';

const url = process.env.DOCS_URL ?? 'https://docs.taji.is';
const baseUrl = process.env.DOCS_BASE_URL ?? '/';
const tabs = nav();
const flat = (items: Item[]): Item[] => items.flatMap((i) => [i, ...flat(i.children ?? [])]);
const itemsOf = (tab: (typeof tabs)[number]) => flat(tab.groups.flatMap((g) => g.items));
const described = new Map(
  tabs.flatMap((t) => itemsOf(t).flatMap((i) => (i.description ? [[i.repoPath, i.description] as const] : []))),
);
const REPO_URL = 'https://github.com/TajiAI/Taji';
const page = (i: Item) => {
  const to = route(i.repoPath);
  return { label: i.label ?? title(i.repoPath), ...(to ? { to } : { href: `${GITHUB}${i.repoPath}` }) };
};
const routesOf = (tab: (typeof tabs)[number]) => itemsOf(tab).flatMap((i) => route(i.repoPath) ?? []);
const headerTabs = tabs.filter((t) => t.label !== 'Contribute');
// A header tab that lands on a page of another tab: Plugins opens on using them, not on building one.
const LANDING: Record<string, string> = { Plugins: route('docs/guide/plugins.md') as string };
const landing = (tab: (typeof tabs)[number]) => LANDING[tab.label] ?? routesOf(tab)[0];
const activeRoutes = (tab: (typeof tabs)[number]) => {
  const elsewhere = new Set(Object.entries(LANDING).filter(([label]) => label !== tab.label).map(([, to]) => to));
  return [...(LANDING[tab.label] ? [LANDING[tab.label]] : []), ...routesOf(tab).filter((r) => !elsewhere.has(r))];
};
const esc = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
// Mermaid reads only hex colours, so the card's is taken from the tokens: an edge label then sits on the card itself.
const card = /--surface-card:\s*(#[0-9a-f]{6})/i.exec(fs.readFileSync(path.join(REPO, 'packages/kit/tokens.css'), 'utf8'))![1];

const docs = (tree: (typeof TREES)[number]) => ({
  id: tree.id,
  // Relative: Docusaurus ships this option to the client, and an absolute one would publish the builder's home.
  path: path.join('..', tree.dir),
  routeBasePath: tree.base,
  include: tree.include,
  exclude: tree.exclude,
  numberPrefixParser: false,
  sidebarPath: `./sidebars.${tree.id}.ts`,
  breadcrumbs: true,
  beforeDefaultRemarkPlugins: [links, alerts, tabBlocks],
});

// postcss-preset-env lowers `@layer` one file at a time, which ranks Infima above the unlayered customCss: keep layers native.
const nativeLayers = () => ({
  name: 'native-css-layers',
  configurePostCss: (options: PostCssOptions) => ({
    ...options,
    plugins: options.plugins.map((p) =>
      Array.isArray(p) && String(p[0]).includes('postcss-preset-env') ? [p[0], { features: { 'cascade-layers': false } }] : p,
    ),
  }),
});

const config: Config = {
  title: 'Taji',
  tagline: 'The open source operating system for trading, built for you and your agent.',
  url,
  baseUrl,
  trailingSlash: true,
  favicon: 'img/taji.png',
  future: { v4: true, faster: true },
  onBrokenLinks: 'throw',
  onBrokenAnchors: 'throw',
  onDuplicateRoutes: 'throw',
  headTags: [
    { tagName: 'meta', attributes: { name: 'color-scheme', content: 'dark' } },
    { tagName: 'link', attributes: { rel: 'describedby', href: `${baseUrl}llms.txt` } },
  ],
  customFields: {
    nav: tabs,
    // The landing's links: client code cannot import lib/pages.ts, which reads the disk.
    routes: Object.fromEntries(tabs.flatMap(itemsOf).map((i) => [i.repoPath, route(i.repoPath)]).filter(([, to]) => to)),
    capabilities: capabilities(),
    counts: counts(),
    providers: providers(),
    features: features(),
    // Scalar draws the API reference's anchors in the browser, so the page declares them for the build's anchor check.
    areaAnchors: areaAnchors().map((a) => a.anchor),
  },
  markdown: {
    format: 'detect',
    mermaid: true,
    hooks: { onBrokenMarkdownLinks: 'throw' },
    parseFrontMatter: async (params) => {
      const result = await params.defaultParseFrontMatter(params);
      const name = path.basename(params.filePath);
      const repoPath = path.relative(REPO, params.filePath).split(path.sep).join('/');
      const description = result.frontMatter.description ?? described.get(repoPath);
      result.frontMatter = {
        ...(description ? { description } : {}),
        ...(name === 'SKILL.md' ? { slug: '/' } : {}),
        ...(name === 'ARCHITECTURE.md' ? { slug: 'architecture' } : {}),
      };
      return result;
    },
  },
  themes: ['@docusaurus/theme-mermaid'],
  presets: [['classic', { docs: docs(TREES[0]), blog: false, theme: { customCss: ['../packages/kit/tokens.css', './src/css/site.css'] } }]],
  // `schema/` serves the wire's OpenAPI document as /wire.json; Scalar's bundle for /api/reference/ is served from here, not a CDN.
  staticDirectories: ['static', '../schema', 'node_modules/@scalar/api-reference/dist/browser'],
  plugins: [
    aiFiles,
    recipes,
    nativeLayers,
    ...TREES.slice(1).map((tree) => ['@docusaurus/plugin-content-docs', docs(tree)] as [string, object]),
  ],
  themeConfig: {
    colorMode: { defaultMode: 'dark', disableSwitch: true, respectPrefersColorScheme: false },
    // Token colours come from site.css, so Prism's theme sets none inline.
    prism: { theme: { plain: {}, styles: [] } },
    mermaid: { theme: { dark: 'dark', light: 'dark' }, options: { look: 'handDrawn', themeVariables: { edgeLabelBackground: card } } },
    navbar: {
      title: 'Taji docs',
      logo: { alt: 'Taji', src: 'img/taji.png' },
      items: [
        ...headerTabs.map((t) => ({
          to: landing(t),
          label: t.label,
          position: 'left' as const,
          activeBaseRegex: `^(${activeRoutes(t).map((r) => esc(baseUrl.replace(/\/$/, '') + r)).join('|')})$`,
        })),
        { type: 'search' as const, position: 'right' as const },
        { type: 'custom-agents', position: 'right' as const },
        { href: REPO_URL, 'aria-label': 'GitHub', className: 'navbar-github', position: 'right' as const },
      ],
    },
    footer: {
      style: 'dark' as const,
      links: [
        {
          title: 'Docs',
          items: headerTabs.map((t) => ({ label: t.label, to: landing(t) })),
        },
        { title: 'Contribute', items: tabs.filter((t) => t.label === 'Contribute').flatMap(itemsOf).map(page) },
        {
          title: 'Taji',
          items: [
            { label: 'GitHub', href: REPO_URL },
            { label: 'Apache-2.0', href: `${GITHUB}LICENSE-APACHE` },
          ],
        },
      ],
      copyright: 'No tracking. Search runs in your browser.',
    },
  },
};

export default config;
