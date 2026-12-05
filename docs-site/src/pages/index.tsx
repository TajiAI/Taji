import { type KeyboardEvent, useEffect, useRef, useState } from 'react';
import Head from '@docusaurus/Head';
import Link from '@docusaurus/Link';
import useBaseUrl from '@docusaurus/useBaseUrl';
import useDocusaurusContext from '@docusaurus/useDocusaurusContext';
import { usePluginData } from '@docusaurus/useGlobalData';
import CodeBlock from '@theme/CodeBlock';
import Layout from '@theme/Layout';
import type * as home from '../../lib/home.ts';
import type { Item, Tab } from '../../lib/pages.ts';
import type { Recipe } from '../../lib/recipes.ts';
import useCopy from '@site/src/useCopy';
import styles from './index.module.css';

// The quickstart's own capture, so the landing shows what the first session draws.
const shot: string = require('../../../docs/guide/examples/first-chart/shot.png').default;

// Every recipe's capture, a hashed asset of the build: a new recipe adds no file under docs-site/.
const shots = require.context('../../../docs/cookbook/examples', true, /^\.\/[^/]+\/shot\.png$/);
// Each feature plugin's picture, in the order the home shows them: a recipe's capture where one exists, else the plugin's own test render.
const FEATURE_SHOTS: Record<string, { shot: string; caption: string; recipe?: string }> = {
  'taji-orderflow': {
    shot: require('../../../docs/cookbook/examples/orderflow-heatmap/shot.png').default,
    caption: "The plugin's generated futures sample, replayed",
    recipe: 'docs/cookbook/orderflow-heatmap.md',
  },
  'taji-gex': {
    shot: require('../../../docs/cookbook/examples/gex-profile/shot.png').default,
    caption: "The plugin's made-up index option chains, replayed",
    recipe: 'docs/cookbook/gex-profile.md',
  },
  'taji-darkpool': {
    shot: require('../../../plugins/taji-darkpool/golden/taji-darkpool.prints.png').default,
    caption: "The plugin's test render, on a generated sample",
  },
  'taji-sectors': {
    shot: require('../../../plugins/taji-sectors/golden/pane.map.png').default,
    caption: "The plugin's test render, on a generated sample",
  },
};
const ORDER = Object.keys(FEATURE_SHOTS);
const STEP: Record<string, number> = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 };

const TASKS = ['docs/guide/app.md', 'docs/guide/first-session.md', 'docs/guide/fit-your-workflow.md', 'docs/guide/agent.md'];

const flat = (items: Item[]): Item[] => items.flatMap((i) => [i, ...flat(i.children ?? [])]);
const itemsOf = (tab: Tab) => flat(tab.groups.flatMap((g) => g.items));

// An index description is a clause after a colon: capitalised here, its `code` spans kept.
const Prose = ({ text }: { text: string }) => (
  <>
    {`${text.charAt(0).toUpperCase()}${text.slice(1)}`
      .split('`')
      .map((part, i) => (i % 2 ? <code key={i}>{part}</code> : part))}
  </>
);

const Arrow = () => (
  <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5">
    <path d="M3 8h10M9 4l4 4-4 4" />
  </svg>
);

function CopyField({ url, name }: { url: string; name: string }) {
  const { status, copy } = useCopy();
  return (
    <div className={styles.field}>
      <code>{url}</code>
      <button type="button" onClick={() => copy(url)} aria-label={`Copy the ${name} URL`}>
        Copy
      </button>
      <span role="status">{status?.text}</span>
    </div>
  );
}

function TryIt() {
  const recipes = usePluginData('taji-recipes') as Recipe[];
  const [selected, setSelected] = useState(recipes[0].slug);
  const panels = useRef<HTMLDivElement>(null);

  const show = (tab: HTMLElement, slug: string) => {
    setSelected(slug);
    window.history.replaceState(window.history.state, '', `#${tab.id}`);
    tab.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  };
  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const tabs = [...e.currentTarget.querySelectorAll<HTMLElement>('[role="tab"]')];
    const at = tabs.indexOf(e.target as HTMLElement);
    const next = e.key === 'Home' ? 0 : e.key === 'End' ? tabs.length - 1 : at + (STEP[e.key] ?? Number.NaN);
    if (at < 0 || Number.isNaN(next)) return;
    e.preventDefault();
    const tab = tabs[(next + tabs.length) % tabs.length];
    tab.focus({ preventScroll: true });
    show(tab, tab.id.slice('try-'.length));
  };

  // A link to #try-<slug> opens that recipe, and so does find-in-page matching inside a hidden panel.
  useEffect(() => {
    const fromHash = () => {
      const slug = decodeURIComponent(window.location.hash).slice('#try-'.length);
      if (window.location.hash.startsWith('#try-') && recipes.some((r) => r.slug === slug)) setSelected(slug);
    };
    const found = (e: Event) => setSelected((e.target as HTMLElement).dataset.slug as string);
    const box = panels.current;
    fromHash();
    window.addEventListener('hashchange', fromHash);
    box?.addEventListener('beforematch', found);
    return () => {
      window.removeEventListener('hashchange', fromHash);
      box?.removeEventListener('beforematch', found);
    };
  }, [recipes]);

  // React writes `hidden` as a boolean: "until-found" keeps a hidden panel's text findable.
  useEffect(() => {
    for (const panel of panels.current?.querySelectorAll<HTMLElement>('[role="tabpanel"]') ?? []) {
      if (panel.dataset.slug !== selected) panel.setAttribute('hidden', 'until-found');
    }
  }, [selected]);

  return (
    <section className={styles.section} aria-labelledby="try">
      <h2 id="try">Try it</h2>
      <div className={styles.try}>
        <div role="tablist" aria-label="Recipes" aria-orientation="vertical" className={styles.recipes} onKeyDown={onKeyDown}>
          {recipes.map((r) => (
            <button
              key={r.slug}
              type="button"
              role="tab"
              id={`try-${r.slug}`}
              aria-selected={r.slug === selected}
              aria-labelledby={`try-${r.slug}-label`}
              aria-describedby={r.description && `try-${r.slug}-description`}
              tabIndex={r.slug === selected ? 0 : -1}
              onClick={(e) => show(e.currentTarget, r.slug)}
            >
              <span id={`try-${r.slug}-label`}>
                <Prose text={r.label} />
              </span>
              {r.description && (
                <span id={`try-${r.slug}-description`}>
                  <Prose text={r.description} />
                </span>
              )}
            </button>
          ))}
        </div>
        <div ref={panels} className={styles.panels}>
          {recipes.map((r) => (
            <div key={r.slug} role="tabpanel" aria-labelledby={`try-${r.slug}-label`} data-slug={r.slug} hidden={r.slug !== selected}>
              <div className={styles.panel}>
                <CodeBlock className={styles.source} language={r.source.name.split('.').pop()} title={r.source.name}>
                  {r.source.code}
                </CodeBlock>
                {'code' in r.picture ? (
                  <CodeBlock className={styles.output} language="json" title={r.picture.name}>
                    {r.picture.code}
                  </CodeBlock>
                ) : (
                  <img
                    className={styles.shot}
                    src={shots(`./${r.slug}/shot.png`).default}
                    alt={r.picture.alt}
                    width={r.picture.width}
                    height={r.picture.height}
                    loading="lazy"
                  />
                )}
                <Link className={styles.open} to={r.to}>
                  Open the recipe
                  <Arrow />
                </Link>
              </div>
            </div>
          ))}
        </div>
      </div>
    </section>
  );
}

// What is Taji's four lead themes (customizable, extensible, open, AI-native) lead as cards; the rest follow as a list.
const PILLARS = 4;

export default function Home() {
  const { siteConfig } = useDocusaurusContext();
  const { nav, routes, capabilities, counts, providers, features } = siteConfig.customFields as {
    nav: Tab[];
    routes: Record<string, string>;
    capabilities: ReturnType<typeof home.capabilities>;
    counts: ReturnType<typeof home.counts>;
    providers: ReturnType<typeof home.providers>;
    features: ReturnType<typeof home.features>;
  };
  const items = new Map(nav.flatMap(itemsOf).map((i) => [i.repoPath, i]));
  const page = (repoPath: string) => {
    const item = items.get(repoPath);
    const to = routes[repoPath];
    if (!item || !to) throw new Error(`${repoPath}: not a page of docs/README.md`);
    return { ...item, to };
  };
  const agent = page('docs/guide/agent.md');
  const tradingview = page('docs/guide/tradingview.md');
  const provider = page('docs/plugins/provider.md');
  const csv = page('docs/cookbook/python-csv-source.md');
  const source = page('docs/plugins/source.md');
  const llms = useBaseUrl('/llms.txt');
  const llmsFull = useBaseUrl('/llms-full.txt');

  return (
    <Layout>
      <Head>
        <title>Taji documentation</title>
        <meta name="description" content={siteConfig.tagline} />
      </Head>
      <main className={styles.page}>
        <section className={styles.hero}>
          <div>
            <h1>Taji documentation</h1>
            <p className={styles.lede}>{siteConfig.tagline}</p>
            <div className={styles.actions}>
              <Link className={styles.primary} to="/guide/first-session/">
                Start the quickstart
                <Arrow />
              </Link>
              <Link className={styles.secondary} to={page('docs/cookbook/README.md').to}>
                Browse the cookbook
              </Link>
            </div>
            <p className={styles.door}>
              Coming from TradingView? <Link to={tradingview.to}>{tradingview.label}</Link>
            </p>
            <ul className={styles.counts}>
              <li>
                <strong>{counts.indicators}</strong> built-in indicators
              </li>
              <li>
                <strong>{counts.plugins}</strong> plugins that ship
              </li>
              <li>
                <strong>{counts.recipes}</strong> captured recipes
              </li>
            </ul>
          </div>
          <img
            className={styles.shot}
            src={shot}
            alt="A daily candlestick chart of a made-up SPY series with volume, labelled CSV source"
            width={1832}
            height={1052}
            fetchPriority="high"
          />
        </section>

        <section className={styles.section} aria-labelledby="tasks">
          <h2 id="tasks">Get started</h2>
          <ul className={styles.cards}>
            {TASKS.map(page).map((p) => (
              <li key={p.repoPath}>
                <article className={styles.card}>
                  <h3>
                    <Link className={styles.cardLink} to={p.to}>
                      {p.label}
                    </Link>
                  </h3>
                  {p.description && (
                    <p>
                      <Prose text={p.description} />
                    </p>
                  )}
                </article>
              </li>
            ))}
          </ul>
        </section>

        <section className={styles.section} aria-labelledby="providers">
          <h2 id="providers">Brokerages and data providers</h2>
          <p className={styles.lead}>
            Link the accounts you already have, or bring any data of your own as a plugin. Each page says what Taji
            reads from it, how to link it and how its plugin works.
          </p>
          {Object.entries(providers).map(([group, list]) => (
            <div key={group} className={styles.providerGroup}>
              <h3>{group}</h3>
              <ul className={styles.providers}>
                {list.map((p) => (
                  <li key={p.id}>
                    <article className={styles.provider}>
                      {p.mark ? (
                        <img className={styles.mark} src={p.mark} alt="" width={36} height={36} />
                      ) : (
                        <span className={styles.mark} aria-hidden="true">
                          {p.name[0]}
                        </span>
                      )}
                      <div>
                        <h4>
                          <Link className={styles.cardLink} to={p.to}>
                            {p.name}
                          </Link>
                          {p.free && <span className={styles.free}>Free</span>}
                        </h4>
                        <p>{p.about}</p>
                      </div>
                    </article>
                  </li>
                ))}
              </ul>
            </div>
          ))}
          <p className={styles.door}>
            Your own data, or a vendor not listed? Any feed, file or database you can read becomes a data source:{' '}
            <Link to={csv.to}>{csv.label}</Link> · <Link to={source.to}>{source.label}</Link> ·{' '}
            <Link to={provider.to}>{provider.label}</Link>
          </p>
        </section>

        <section className={styles.section} aria-labelledby="features">
          <h2 id="features">Advanced plugins</h2>
          <p className={styles.lead}>
            Order flow, dealer gamma, dark pool prints and a sector heatmap, each a plugin you can read, fork or
            replace. Each draws from data a linked provider supplies.
          </p>
          <ul className={styles.features}>
            {[...features].sort((a, b) => ORDER.indexOf(a.id) - ORDER.indexOf(b.id)).map((f) => {
              const look = FEATURE_SHOTS[f.id];
              if (!look) throw new Error(`${f.id}: no picture in FEATURE_SHOTS`);
              return (
                <li key={f.id}>
                  <article className={styles.feature}>
                    <figure>
                      <img src={look.shot} alt={`${f.name}: ${look.caption}`} loading="lazy" />
                      <figcaption>{look.caption}</figcaption>
                    </figure>
                    <div className={styles.featureBody}>
                      <h3>
                        <Link className={styles.cardLink} to={f.to}>
                          {f.name}
                        </Link>
                      </h3>
                      <p>{f.summary}</p>
                      <p className={styles.needs}>
                        <strong>Needs</strong> {f.needs}
                      </p>
                      {look.recipe && (
                        <Link className={styles.recipeLink} to={page(look.recipe).to}>
                          Recipe: {page(look.recipe).label}
                        </Link>
                      )}
                    </div>
                  </article>
                </li>
              );
            })}
          </ul>
        </section>

        <section className={styles.section} aria-labelledby="capabilities">
          <h2 id="capabilities">What Taji can do</h2>
          <p className={styles.lead}>{capabilities.lead}</p>
          <ul className={styles.pillars}>
            {capabilities.themes.slice(0, PILLARS).map((t) => (
              <li key={t.title}>
                <article className={styles.card}>
                  <h3>
                    <Link className={styles.cardLink} to={t.to}>
                      {t.title}
                    </Link>
                  </h3>
                  <p>
                    <Prose text={t.claim} />
                  </p>
                </article>
              </li>
            ))}
          </ul>
          <ul className={styles.themes}>
            {capabilities.themes.slice(PILLARS).map((t) => (
              <li key={t.title}>
                <h3>
                  <Link to={t.to}>{t.title}</Link>
                </h3>
                <p>
                  <Prose text={t.claim} />
                </p>
              </li>
            ))}
          </ul>
        </section>

        <TryIt />

        <section className={styles.section} aria-labelledby="explore">
          <h2 id="explore">Explore the docs</h2>
          <ul className={styles.cards}>
            {nav.map((tab) => {
              const all = itemsOf(tab);
              const to = all.map((i) => routes[i.repoPath]).find(Boolean) as string;
              return (
                <li key={tab.label}>
                  <article className={styles.card}>
                    <h3>
                      <Link className={styles.cardLink} to={to}>
                        {tab.label}
                      </Link>
                    </h3>
                    <p>{tab.description}</p>
                    <small>{all.length === 1 ? '1 page' : `${all.length} pages`}</small>
                  </article>
                </li>
              );
            })}
          </ul>
        </section>

        <section className={styles.agent} aria-labelledby="agent">
          <div>
            <h2 id="agent">For your agent</h2>
            <p>
              Every page is also Markdown: add <code>.md</code> to its URL. Point your agent at the index, or give it
              the whole set in one file.
            </p>
          </div>
          <dl>
            <dt>
              <Link to={agent.to}>{agent.label}</Link>
            </dt>
            <dd>{agent.description && <Prose text={agent.description} />}</dd>
            <dt>
              <a href={llms}>llms.txt</a>
            </dt>
            <dd>
              The index: every page, a line each.
              <CopyField url={new URL(llms, siteConfig.url).href} name="llms.txt" />
            </dd>
            <dt>
              <a href={llmsFull}>llms-full.txt</a>
            </dt>
            <dd>Every page in one file, for tools that read files rather than chats.</dd>
            <dt>The page menu</dt>
            <dd>Under every title: copy the page as Markdown, or open it in Claude, ChatGPT, Gemini or Grok.</dd>
            <dt>
              <Link to="/skill/">The Taji skill</Link>
            </dt>
            <dd>The reference your agent loads to drive Taji.</dd>
          </dl>
        </section>
      </main>
    </Layout>
  );
}
