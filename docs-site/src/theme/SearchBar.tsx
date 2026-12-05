import { useEffect, useRef, useState } from 'react';
import type { KeyboardEvent } from 'react';
import BrowserOnly from '@docusaurus/BrowserOnly';
import Link from '@docusaurus/Link';
import useBaseUrl from '@docusaurus/useBaseUrl';
import styles from './SearchBar.module.css';

type Sub = { url: string; title: string; excerpt: string };
type Hit = { url: string; title: string; excerpt: string; subs: Sub[] };
type Pagefind = {
  init(): Promise<void>;
  debouncedSearch(
    query: string,
    options?: object,
    wait?: number,
  ): Promise<{ results: { data(): Promise<{ url: string; excerpt: string; meta: { title?: string }; sub_results: Sub[] }> }[] } | null>;
};
type Status = 'idle' | 'loading' | 'ready' | 'missing';

// Docusaurus appends a zero-width space to each heading's anchor link.
const clean = (title: string) => title.replace(/\u200b/g, '').trim();
const SHOWN = 8;
const SUBS = 3;

const Icon = () => (
  <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5">
    <circle cx="7" cy="7" r="4.5" />
    <path d="m10.5 10.5 3 3" />
  </svg>
);

let loading: Promise<Pagefind> | undefined;
// Pagefind indexes the build: `docusaurus start` has no /pagefind/. Kept at module level so a route change that remounts the bar does not reload it.
const load = (bundle: string) =>
  (loading ??=
    process.env.NODE_ENV === 'development'
      ? Promise.reject(new Error('dev server'))
      : import(/* webpackIgnore: true */ bundle).then(async (p: Pagefind) => {
          await p.init();
          return p;
        }));

function Search() {
  const bundle = useBaseUrl('/pagefind/pagefind.js');
  const [mac] = useState(() => /Mac|iPhone|iPad/.test(navigator.userAgent));
  const [status, setStatus] = useState<Status>('idle');
  const [query, setQuery] = useState('');
  const [hits, setHits] = useState<Hit[] | null>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const pagefind = useRef<Pagefind>(undefined);

  const open = () => {
    const d = dialog.current;
    if (!d || d.open) return;
    // Focus the trigger first so the native close puts focus back on it, whichever way the dialog opened.
    trigger.current?.focus();
    d.showModal();
    input.current?.select();
    if (status !== 'idle') return;
    setStatus('loading');
    load(bundle).then(
      (p) => {
        pagefind.current = p;
        setStatus('ready');
      },
      () => setStatus('missing'),
    );
  };

  useEffect(() => {
    const onKey = (e: globalThis.KeyboardEvent) => {
      const el = e.target as HTMLElement;
      const typing = el.closest('input, textarea, select, [contenteditable]') !== null;
      const chord = (e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === 'k';
      const slash = e.key === '/' && !e.metaKey && !e.ctrlKey && !e.altKey && !typing;
      if (!chord && !slash) return;
      e.preventDefault();
      open();
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  });

  useEffect(() => {
    const p = pagefind.current;
    if (!p || status !== 'ready') return;
    if (!query.trim()) {
      setHits(null);
      return;
    }
    let stale = false;
    (async () => {
      const found = await p.debouncedSearch(query, {}, 150);
      if (!found || stale) return;
      const data = await Promise.all(found.results.slice(0, SHOWN).map((r) => r.data()));
      if (stale) return;
      setHits(
        data.map((d) => ({
          url: d.url,
          title: clean(d.meta.title ?? d.url),
          excerpt: d.excerpt,
          subs: d.sub_results
            .filter((s) => s.url !== d.url)
            .slice(0, SUBS)
            .map((s) => ({ ...s, title: clean(s.title) })),
        })),
      );
    })();
    return () => {
      stale = true;
    };
  }, [query, status]);

  const links = () => [...(list.current?.querySelectorAll<HTMLAnchorElement>('a') ?? [])];
  const onKeyDown = (e: KeyboardEvent) => {
    const all = links();
    const at = all.indexOf(document.activeElement as HTMLAnchorElement);
    if (e.key === 'ArrowDown') {
      all[at + 1]?.focus();
    } else if (e.key === 'ArrowUp') {
      if (at > 0) all[at - 1].focus();
      else input.current?.focus();
    } else if (e.key === 'Enter' && at < 0) {
      all[0]?.click();
    } else {
      return;
    }
    e.preventDefault();
  };

  const message =
    status === 'missing'
      ? 'No search index in this build. Run `make docs`, then `pnpm --dir docs-site serve`.'
      : status === 'loading'
        ? 'Loading the index'
        : hits === null
          ? ''
          : hits.length === 0
            ? `No results for “${query.trim()}”`
            : `${hits.length} ${hits.length === 1 ? 'page' : 'pages'}`;

  return (
    <>
      <button
        ref={trigger}
        type="button"
        className={styles.trigger}
        aria-label="Search"
        aria-haspopup="dialog"
        aria-keyshortcuts="Control+K Meta+K /"
        onClick={open}
      >
        <Icon />
        <span className={styles.label}>Search</span>
        <kbd className={styles.kbd}>{mac ? '⌘K' : 'Ctrl K'}</kbd>
      </button>
      <dialog
        ref={dialog}
        className={styles.dialog}
        aria-labelledby="search-title"
        onClick={(e) => e.target === dialog.current && dialog.current.close()}
      >
        <div className={styles.panel} onKeyDown={onKeyDown}>
          <h1 id="search-title" className={styles.hidden}>
            Search the docs
          </h1>
          <input
            ref={input}
            type="text"
            role="searchbox"
            enterKeyHint="search"
            className={styles.input}
            placeholder="Search the docs"
            aria-label="Search the docs"
            autoComplete="off"
            spellCheck={false}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          <div role="status" className={styles.status}>
            {message}
          </div>
          <div ref={list} className={styles.results} onClick={(e) => (e.target as Element).closest('a') && dialog.current?.close()}>
            {hits?.map((h) => (
              <section key={h.url} className={styles.hit}>
                <Link to={h.url} className={styles.page}>
                  <span className={styles.title}>{h.title}</span>
                  <span className={styles.excerpt} dangerouslySetInnerHTML={{ __html: h.excerpt }} />
                </Link>
                {h.subs.map((s) => (
                  <Link key={s.url} to={s.url} className={styles.sub}>
                    <span className={styles.heading}>{s.title}</span>
                    <span className={styles.excerpt} dangerouslySetInnerHTML={{ __html: s.excerpt }} />
                  </Link>
                ))}
              </section>
            ))}
          </div>
        </div>
      </dialog>
    </>
  );
}

export default function SearchBar() {
  return (
    <BrowserOnly
      fallback={
        <button type="button" className={styles.trigger} aria-label="Search" disabled>
          <Icon />
          <span className={styles.label}>Search</span>
        </button>
      }
    >
      {() => <Search />}
    </BrowserOnly>
  );
}
