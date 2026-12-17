import { useEffect, useId, useRef } from 'react';
import Link from '@docusaurus/Link';
import { useLocation } from '@docusaurus/router';
import useBaseUrl from '@docusaurus/useBaseUrl';
import useDocusaurusContext from '@docusaurus/useDocusaurusContext';
import useGlobalData from '@docusaurus/useGlobalData';
import useCopy from '@site/src/useCopy';
import styles from './AgentsMenu.module.css';

const Terminal = () => (
  <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5">
    <path d="m3 5 3 3-3 3M8 12h5" />
  </svg>
);
const Chevron = () => (
  <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5">
    <path d="m4 6 4 4 4-4" />
  </svg>
);

type DocsData = Record<string, { versions: { docs: { path: string }[] }[] }>;

export default function AgentsMenu({ mobile }: { mobile?: boolean }) {
  const { siteConfig } = useDocusaurusContext();
  const id = useId();
  const root = useRef<HTMLDivElement>(null);
  const popover = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const { status, copy } = useCopy();

  const here = useLocation().pathname.replace(/\/$/, '');
  const docs = useGlobalData()['docusaurus-plugin-content-docs'] as DocsData;
  const isDoc = Object.values(docs).some((plugin) =>
    plugin.versions.some((v) => v.docs.some((d) => d.path.replace(/\/$/, '') === here)),
  );
  const llms = useBaseUrl('/llms.txt');
  const llmsFull = useBaseUrl('/llms-full.txt');
  const twin = `${here}.md`;

  useEffect(() => {
    const box = root.current;
    const menu = popover.current;
    const button = trigger.current;
    if (!box || !menu || !button) return;
    const abort = new AbortController();
    const { signal } = abort;
    // aria-expanded follows the popover; Esc and light dismiss close it natively and return focus.
    menu.addEventListener(
      'toggle',
      (e) => button.setAttribute('aria-expanded', String((e as ToggleEvent).newState === 'open')),
      { signal },
    );
    // Tab out of the trigger or the menu closes it; so does following a link.
    box.addEventListener(
      'focusout',
      (e) => {
        const to = e.relatedTarget as Node | null;
        if (to && !box.contains(to)) menu.hidePopover();
      },
      { signal },
    );
    menu.addEventListener(
      'click',
      (e) => {
        if ((e.target as Element).closest('a')) menu.hidePopover();
      },
      { signal },
    );
    return () => abort.abort();
  }, []);

  // The header carries the menu at every width: the drawer would only repeat it.
  if (mobile) return null;

  const row = (key: string, name: string, hint: string, href: string) => (
    <li>
      <a href={href}>
        <span>{name}</span>
        <small>{hint}</small>
      </a>
      <button type="button" onClick={() => copy(new URL(href, siteConfig.url).href, key)}>
        {status?.key === key ? status.text : 'Copy URL'}
      </button>
    </li>
  );
  const link = (name: string, hint: string, to: string) => (
    <li>
      <Link to={to}>
        <span>{name}</span>
        <small>{hint}</small>
      </Link>
    </li>
  );

  return (
    <div ref={root} className={styles.box} data-pagefind-ignore>
      <button
        ref={trigger}
        type="button"
        className={styles.trigger}
        aria-label="For agents"
        aria-expanded="false"
        aria-controls={`agents-${id}`}
        popoverTarget={`agents-${id}`}
      >
        <Terminal />
        <span className={styles.label}>For agents</span>
        <Chevron />
      </button>
      <div id={`agents-${id}`} popover="auto" className={styles.menu} ref={popover}>
        <ul aria-label="For agents">
          {row('llms', 'llms.txt', 'The index', llms)}
          {row('full', 'llms-full.txt', 'Every page in one file (1.5 MB, for tools that read files, not chats)', llmsFull)}
          {isDoc && (
            <li>
              <a href={twin}>
                <span>This page as Markdown</span>
                <small>Open this page's Markdown</small>
              </a>
            </li>
          )}
          {link('The Taji skill', 'The reference your agent loads, rendered here', '/skill/')}
          {link('Connect over MCP', 'Give your agent Taji over MCP', '/guide/agent/')}
        </ul>
        <span role="status" className={styles.status}>
          {status?.text}
        </span>
      </div>
    </div>
  );
}
