import { useEffect, useRef, useState } from 'react';
import useDocusaurusContext from '@docusaurus/useDocusaurusContext';
import { useLocation } from '@docusaurus/router';
import Claude from '../../../ui/src/art/logos/claude.svg';
import ChatGPT from '../../../ui/src/art/logos/codex.svg';
import Grok from '../../../ui/src/art/logos/grok.svg';

const ITEMS = 'a[href], button';

const Copy = () => (
  <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5">
    <rect x="5" y="5" width="8" height="8" rx="1.5" />
    <path d="M3 10.5V4a1.5 1.5 0 0 1 1.5-1.5H11" />
  </svg>
);
const Chevron = () => (
  <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5">
    <path d="m4 6 4 4 4-4" />
  </svg>
);
const External = () => (
  <svg aria-hidden="true" width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5">
    <path d="M6 3H3v10h10v-3M9 3h4v4M13 3 7 9" />
  </svg>
);

export default function PageActions() {
  const { siteConfig } = useDocusaurusContext();
  const twinPath = `${useLocation().pathname.replace(/\/$/, '')}.md`;
  const twin = `${siteConfig.url}${twinPath}`;
  const prompt = `Read ${twin} so I can ask questions about it.`;
  const q = encodeURIComponent(prompt);

  const [message, setMessage] = useState('');
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const trigger = useRef<HTMLButtonElement>(null);
  const popover = useRef<HTMLDivElement>(null);
  const group = useRef<HTMLDivElement>(null);
  const keyboardOpen = useRef(false);

  const say = (text: string) => {
    clearTimeout(timer.current);
    setMessage(text);
    timer.current = setTimeout(() => setMessage(''), 2000);
  };
  const copyPage = async () => {
    try {
      await navigator.clipboard.write([
        new ClipboardItem({
          'text/plain': fetch(twinPath).then((r) => {
            if (!r.ok) throw new Error(`${twinPath}: ${r.status}`);
            return r.text();
          }),
        }),
      ]);
      say('Copied');
    } catch {
      say('Copy failed');
    }
  };
  const copyPrompt = async () => {
    try {
      await navigator.clipboard.writeText(prompt);
      say('Prompt copied');
    } catch {
      say('Copy failed');
    }
  };

  useEffect(() => {
    const menu = popover.current;
    const list = group.current;
    const button = trigger.current;
    if (!menu || !list || !button) return;
    const items = () => [...list.querySelectorAll<HTMLElement>(ITEMS)];
    const abort = new AbortController();
    const { signal } = abort;

    // aria-expanded follows the popover, and only a keyboard open enters it.
    menu.addEventListener(
      'toggle',
      (e) => {
        const open = (e as ToggleEvent).newState === 'open';
        button.setAttribute('aria-expanded', String(open));
        if (open && keyboardOpen.current) items()[0]?.focus();
        keyboardOpen.current = false;
      },
      { signal },
    );
    // Tab out of the menu closes it; so does activating an item.
    menu.addEventListener(
      'focusout',
      (e) => {
        const to = e.relatedTarget as Node | null;
        if (to && !menu.contains(to)) menu.hidePopover();
      },
      { signal },
    );
    menu.addEventListener('click', (e) => {
      if ((e.target as Element).closest(ITEMS)) menu.hidePopover();
    }, { signal });
    list.addEventListener(
      'pointermove',
      (e) => {
        const item = (e.target as Element).closest<HTMLElement>(ITEMS);
        if (item && item !== document.activeElement) item.focus();
      },
      { signal },
    );

    // focusgroup="menu" gives no role in every engine yet: the roles are always ours.
    list.setAttribute('role', 'menu');
    for (const item of items()) item.setAttribute('role', 'menuitem');
    // Chromium before 150 has no focusgroup: arrow keys, Home and End are ours.
    if (!('focusGroup' in HTMLElement.prototype)) {
      list.addEventListener(
        'keydown',
        (e) => {
          if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(e.key)) return;
          const all = items();
          const at = all.indexOf(document.activeElement as HTMLElement);
          if (at < 0) return;
          const next =
            e.key === 'Home' ? 0 : e.key === 'End' ? all.length - 1 : (at + (e.key === 'ArrowUp' ? -1 : 1) + all.length) % all.length;
          e.preventDefault();
          e.stopImmediatePropagation();
          all[next].focus({ preventScroll: true });
        },
        { signal, capture: true },
      );
    }
    return () => abort.abort();
  }, []);

  return (
    <div className="page-actions" data-pagefind-ignore>
      <button type="button" onClick={copyPage}>
        <Copy /> Copy page
      </button>
      <button
        ref={trigger}
        id="page-actions-trigger"
        type="button"
        aria-label="More page actions"
        aria-haspopup="menu"
        aria-expanded="false"
        commandFor="page-menu"
        command="toggle-popover"
        onClick={(e) => {
          keyboardOpen.current = e.detail === 0;
        }}
        onKeyDown={(e) => {
          if (e.key !== 'ArrowDown') return;
          e.preventDefault();
          if (popover.current?.matches(':popover-open')) group.current?.querySelector<HTMLElement>(ITEMS)?.focus();
          else trigger.current?.click();
        }}
      >
        <Chevron />
      </button>
      <div id="page-menu" popover="auto" ref={popover}>
        <div focusgroup="menu nomemory" aria-labelledby="page-actions-trigger" ref={group}>
          <button type="button" onClick={copyPage}>
            <Copy />
            <span>
              <span>Copy page</span>
              <small>Copy this page as Markdown</small>
            </span>
          </button>
          <a href={twinPath}>
            <span>
              <span>View as Markdown</span>
              <small>Open this page's Markdown</small>
            </span>
          </a>
          <hr />
          <a href={`https://claude.ai/new?q=${q}`} target="_blank" rel="noopener noreferrer" onClick={copyPrompt}>
            <Claude aria-hidden="true" width={16} height={16} />
            <span>
              <span>Open in Claude</span>
              <small>Ask about this page. The prompt is copied too</small>
            </span>
            <External />
          </a>
          <a href={`https://chatgpt.com/?hints=search&q=${q}`} target="_blank" rel="noopener noreferrer">
            <ChatGPT aria-hidden="true" width={16} height={16} />
            <span>
              <span>Open in ChatGPT</span>
              <small>Ask questions about this page</small>
            </span>
            <External />
          </a>
          <a href="https://gemini.google.com/app" target="_blank" rel="noopener noreferrer" onClick={copyPrompt}>
            <span>
              <span>Open in Gemini</span>
              <small>Copies the prompt to paste in Gemini</small>
            </span>
            <External />
          </a>
          <a href={`https://grok.com/?q=${q}`} target="_blank" rel="noopener noreferrer">
            <Grok aria-hidden="true" width={16} height={16} />
            <span>
              <span>Open in Grok</span>
              <small>Ask questions about this page</small>
            </span>
            <External />
          </a>
        </div>
      </div>
      <span role="status">{message}</span>
    </div>
  );
}
